# Add-ons other agent harnesses shipped lately, and which ones zWork should ship

> Line references to `memory.rs` describe the old single-file memory at commit 7541954. It is now the `sidecar-rust/src/memory/` folder (see [docs/MEMORY.md](../MEMORY.md)).

Date: 2026-11-29. Method: I read the source at pinned tags of Codex (`rust-v0.172.0`), Hermes Agent (`v0.23.5`), opencode (`v2.4.2`), Goose (`v1.61.1`) and the skills CLI (`v1.9.1`). I also read the Claude Code docs and its changelog at `v2.1.332`, the MCP `2026-07-28` spec at commit `1f91d49`, Composio's docs and first-party engineering posts. Then I compared each finding with zWork's sidecar at `f5f16d2` (`site/redesign`). Nothing I downloaded was run, built or installed. File and line references for other projects point to those tags. zWork references are `path:line` from the repo root.

This note covers add-ons: skills, plugins, MCP servers, tools and memory. Its earlier companions already cover Anthropic's tool search with `defer_loading`, programmatic tool calling, the `memory_20250818` tool, context editing, ACE, Mastra, Letta, Mem0 and observation masking, so this note does not repeat them. See [agent-memory-and-token-efficiency.md](agent-memory-and-token-efficiency.md), [harness-engineering.md](harness-engineering.md) and [opencode-internals.md](opencode-internals.md).

Numbers that come only from the vendor are marked **self-reported**. Anything I could not confirm is marked **(unverified)**.

## At a glance

- **Skills are a settled format, and every harness now budgets them.**
  - The Agent Skills spec expects about 100 tokens of name and description up front, and a body under 5,000 tokens. Detail goes into separate files ([spec](https://agentskills.io/specification)).
  - Codex caps its skill list at 2% of the context window, or 8,000 characters ([render.rs](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/ext/skills/src/render.rs#L23-L30)).
  - zWork already caps its list ([`skills.rs:124`](../../sidecar-rust/src/skills.rs)). But `read_skill` always loads the whole file, and three bundled skills are 33k–45k characters.
- **Plugins are the new unit of install.** A plugin is one folder that holds skills, connector (MCP) settings and sometimes hooks.
  - Claude Code, Codex and Goose all install plugins.
  - Codex reads Claude's and Cursor's plugin manifests as well as its own ([protocol.rs](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/exec-server-protocol/src/protocol.rs#L56-L60)).
  - zWork installs single skills from skills.sh and nothing else.
- **Anthropic's free small-business plugin fits zWork's audience closely.**
  - It has 44 skills under Apache-2.0: invoice chasing, bills, month-end close, payroll prep, tax prep, inbox triage and reports ([repo](https://github.com/anthropics/knowledge-work-plugins/tree/5e504ae/small-business)).
  - Every skill works from a CSV, a pasted email or a PDF when no app is connected.
  - Nothing sends or pays without the owner's yes.
  - zWork's office shelf lists one of these skills today.
- **The way to offer many connectors is search, not loading.**
  - Claude Code ([docs](https://code.claude.com/docs/en/mcp)) and Composio's sessions ([docs](https://docs.composio.dev/docs/sessions.md)) load only names until the model asks for a tool.
  - Codex does the ranking on the user's machine with BM25 ([tool_search.rs](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/core/src/tools/handlers/tool_search.rs#L14-L17)). That part ports to GLM and DeepSeek.
  - zWork does this for Composio (`use_app`). Every tool from a user-added MCP server is still sent on every call ([`harness_turn.rs:2079`](../../sidecar-rust/src/agent/harness_turn.rs)).
- **Memory add-ons are converging on two things:** search over past chats, and memory the agent can edit, not only append to.
  - Hermes has both: SQLite FTS5 session search, and add/replace/remove/patch on memory ([memory_tool.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/memory_tool.py#L108-L115)).
  - zWork has neither. Its `replace` and `remove` functions exist but nothing calls them.
  - zWork's bundled SQLite already has FTS5 compiled in, so past-chat search needs no new dependency.
- **Agents now write their own skills, behind a gate.**
  - Hermes stages agent-written skills for approval, then retires unused ones after 14 and 30 days ([curator.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/agent/curator.py#L42-L46)).
  - Codex's memory job can write skills too.
  - zWork has no path for "do this the same way next month" to become a skill.
- **Code execution cuts tokens on bulk data.**
  - Anthropic's example falls from 150,000 to 2,000 tokens (**self-reported**, [post](https://www.anthropic.com/engineering/code-execution-with-mcp)).
  - opencode's version is a small interpreter that can only call the host's tools ([README](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/codemode/README.md)). That design suits a signed binary better than running Python.
- **MCP changed its handshake.**
  - The `2026-07-28` revision drops `initialize` for per-request versions, and servers must answer `server/discover` ([versioning](https://github.com/modelcontextprotocol/modelcontextprotocol/blob/1f91d49/docs/specification/2026-07-28/basic/versioning.mdx)).
  - zWork speaks only the older `2025-06-18` handshake ([`transport.rs:28`](../../sidecar-rust/src/connectors/mcp/transport.rs)).
  - MCP servers can now ship skills too, through an official extension.

## 1. Skills and plugins: packaging, picking and loading

### 1.1 The skill format and its size rules

- The [Agent Skills spec](https://agentskills.io/specification) (repo HEAD `83021e2`) describes three levels of loading:
  - name and description at start-up, about 100 tokens;
  - the `SKILL.md` body when the skill is used, under 5,000 tokens recommended;
  - extra files only when needed.
  - It also asks for a `SKILL.md` under 500 lines, with file references only one level deep.
- Anthropic introduced skills and later published them as an open standard ([post](https://www.anthropic.com/engineering/equipping-agents-for-the-real-world-with-agent-skills)).
- zWork's loader is a port of pi's and follows this spec ([`harness/skills.rs:1-12`](../../sidecar-rust/src/harness/skills.rs)).

### 1.2 Keeping the skill list small

- **Codex** gives the skill list 2% of the context window, defaulting to 8,000 characters. It cuts each description to 1,024 characters. If the list still doesn't fit, it drops every description and warns ([render.rs:23-30](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/ext/skills/src/render.rs#L23-L30)).
- **Codex is also building a selector** that picks skills by relevance with fielded BM25 ([dynamic_skill_selector](https://github.com/openai/codex/tree/rust-v0.172.0/codex-rs/ext/skills/src/dynamic_skill_selector)). It is not on by default **(unverified: how far it has rolled out)**.
- **Claude Code** tells users what a plugin costs before they install it ([install docs](https://code.claude.com/docs/en/plugins/install.md)):
  - For official-marketplace plugins it shows two **Context cost** estimates: tokens added every turn, and tokens added when a skill is used.
  - `claude plugin details` shows the always-on tokens.
  - Plugins left unused are grouped under **Not used recently**.
  - Its plugins page says each skill's name and description sit in context on every turn ([plugins docs](https://code.claude.com/docs/en/plugins.md)).
- **zWork already has a cap.**
  - `render_listing` shows 60 of the user's own skills, cuts descriptions to 150 characters, and lists up to 40 more by name only ([`skills.rs:124-146`](../../sidecar-rust/src/skills.rs)).
  - It also keeps 12 specialist skills out of paperwork runs ([`skills.rs:107`](../../sidecar-rust/src/skills.rs)).
  - What's missing: the Skills page doesn't show what each skill costs, and nothing picks skills by relevance.

### 1.3 Loading a skill in parts

- **Goose's `load_skill`** takes a name like `skill/relative/path` and returns just that supporting file ([operation.rs:96-147](https://github.com/block/goose/blob/v1.61.1/crates/oi-kit-agent/src/skills/operation.rs#L96-L147)).
- **zWork's `read_skill`** returns the whole `SKILL.md` every time ([`skills.rs:89-105`](../../sidecar-rust/src/skills.rs); schema at [`tools/mod.rs:222`](../../sidecar-rust/src/tools/mod.rs)).
  - Real results reached 63,746 characters ([README](README.md), item 9).
  - Three bundled skills are far over the spec's guide: `uiux-pro-max` is 44,777 characters, `skill-creator` 33,168 and `claude-api` 32,987. At about 4 characters per token (an estimate), that's 8k–11k tokens each.
  - `docx` is 20,372 characters, right at the guide.

### 1.4 Plugins: skills, connectors and hooks in one install

- **Claude Code** plugins bundle skills, agents, hooks and MCP servers, and are shared through marketplaces ([plugins docs](https://code.claude.com/docs/en/plugins.md)).
- **Codex** uses one plugin format for ChatGPT and Codex, holding skills, MCP servers and hooks ([docs](https://learn.chatgpt.com/docs/plugins.md)).
  - Its loader looks for `.codex-plugin/plugin.json`, then `.claude-plugin/plugin.json`, then `.cursor-plugin/plugin.json` ([protocol.rs:56-60](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/exec-server-protocol/src/protocol.rs#L56-L60)).
  - A root `plugin.json` that declares the "Agent Plugins v1" schema (`agent-plugins.org`) wins over all three ([plugin_namespace.rs:12-17, 43-80](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/utils/plugins/src/plugin_namespace.rs#L43-L80)). I did not read that spec **(unverified: who maintains it)**.
- **Goose** installs plugins in the Open Plugins format (`.goose-plugin/plugin.json`, `.plugin/plugin.json` or `plugin.json`).
  - It imports their skills and checks their MCP server entries ([open_plugins.rs:14-21, 68-127](https://github.com/block/goose/blob/v1.61.1/crates/goose/src/plugins/formats/open_plugins.rs#L14-L21)).
  - It also reads Gemini extensions ([gemini.rs](https://github.com/block/goose/blob/v1.61.1/crates/goose/src/plugins/formats/gemini.rs)).
  - It has install and update commands ([plugin.rs](https://github.com/block/goose/blob/v1.61.1/crates/goose-cli/src/commands/plugin.rs)).
- **Anthropic's [knowledge-work-plugins](https://github.com/anthropics/knowledge-work-plugins/tree/5e504ae)** (Apache-2.0, commit `5e504ae`, 2026-11-23) has 19 plugin folders, including `finance`, `productivity`, `operations` and `small-business`.
  - `small-business` is version 1.35.2 ([plugin.json](https://github.com/anthropics/knowledge-work-plugins/blob/5e504ae/small-business/.claude-plugin/plugin.json)).
  - It has 44 skill folders. One is a router (`smb-router`) and one is onboarding (`smb-onboard`). The rest are workflows such as `invoice-chase`, `ap-processor`, `pay-the-bills`, `close-month`, `month-end-prep`, `cash-flow-snapshot`, `payroll-prep`, `tax-prep`, `tax-season-organizer`, `inbox-manager`, `report-builder`, `contract-review` and `proposal-builder` ([skills folder](https://github.com/anthropics/knowledge-work-plugins/tree/5e504ae/small-business/skills)).
  - Its `.mcp.json` lists hosted connectors such as Airwallex, Atlassian, Canva, DocuSign, Expensify, Gmail and Google Calendar ([.mcp.json](https://github.com/anthropics/knowledge-work-plugins/blob/5e504ae/small-business/.mcp.json)).
  - The README says every skill also works from a CSV export, a pasted email or an uploaded PDF. Nothing is sent, posted or paid without the owner's yes ([README](https://github.com/anthropics/knowledge-work-plugins/blob/5e504ae/small-business/README.md)).
- **zWork today.**
  - `skills_store.rs` installs one skill at a time from skills.sh. Its `OFFICE_SHELF` already includes `anthropics/knowledge-work-plugins/invoice-chase` ([`skills_store.rs:36`](../../sidecar-rust/src/skills_store.rs)).
  - It doesn't read plugin manifests, so a plugin's router, onboarding skill and connector list are lost.
  - zWork's MCP config reader understands many `mcpServers` dialects ([`connectors/mcp/config.rs:1-20, 96`](../../sidecar-rust/src/connectors/mcp/config.rs)). Reading a plugin's `.mcp.json` would be a small step from there.
  - zWork's MCP client sends only static headers and has no OAuth sign-in ([`transport.rs:168, 530`](../../sidecar-rust/src/connectors/mcp/transport.rs)). Hosted servers like those in `.mcp.json` usually need a sign-in **(unverified per server)**. Many of the same apps (Gmail, Calendar) are already in the Composio storefront.

### 1.5 Skills served by MCP servers

- MCP now has an official Skills extension, `io.modelcontextprotocol/skills` ([ext-skills README at `ba23984`](https://github.com/modelcontextprotocol/ext-skills/tree/ba23984)).
  - Its proposal, SEP-2640, is Final. The extension itself is at the Beta stage.
  - It is built on MCP resources and written against `2026-07-28`.
- Claude Code 2.1.332 added skills from MCP servers as a beta, shown as `server:skill` ([CHANGELOG](https://github.com/anthropics/claude-code/blob/v2.1.332/CHANGELOG.md)).
- opencode has an `mcp_skills` plugin that checks a digest before using a server's skill ([mcp-skill.ts](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/core/src/plugin/mcp-skill.ts)).
  - Skills are named `<server>:<skill>`. A server that offers skills no longer has its instructions added to the prompt ([flag.ts:27](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/schema/src/config/flag.ts#L27-L28)).
  - It sits behind a flag, and opencode flags are off in release builds ([resolve.ts:21-22](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/core/src/flag/resolve.ts#L21-L22)).
- zWork takes only tools and server instructions from MCP servers. The instructions are capped at 2,000 characters ([`harness_turn.rs:648`](../../sidecar-rust/src/agent/harness_turn.rs)).

### 1.6 Agents that write their own skills

- **Hermes** has a `skill_manage` tool with create, edit, patch and delete.
  - Writes pass a gate that can hold them as "staged" for the user to approve ([skill_manager_tool.py:670-690](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/skill_manager_tool.py#L670-L690)).
  - After a turn, Hermes can fork the agent in the background and ask whether a skill or memory should be saved. The fork reuses the parent's model and cached prompt, so it hits the same cache ([background_review.py:1-6](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/agent/background_review.py#L1-L6)).
  - By default it nudges every 10 turns ([agent_init.py:1219-1221](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/agent/agent_init.py#L1219-L1221)).
- **The Hermes curator** runs when the agent has been idle at least 2 hours and the last run is over 7 days old.
  - It marks agent-made skills stale after 14 days unused and archives them after 30. Pinned skills are exempt.
  - LLM merging of skills is off by default ([curator.py:42-46](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/agent/curator.py#L42-L46); [docs](https://hermes-agent.nousresearch.com/docs/user-guide/features/curator)).
- **Codex's memory consolidation** prompt may write `skills/<skill-name>/` folders inside its memory folder ([consolidation.md:30](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/memories/write/templates/memories/consolidation.md#L30)).
- **opencode's `home_memory` plugin** (behind a flag) runs at most once a day. It reads up to 200,000 characters of recent transcripts to update memory ([home-memory.ts:14-17, 57, 90](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/core/src/plugin/home-memory.ts#L14-L17)).
  - With the `project_overlay` flag, the skills that home memory builds for the user are kept in a personal config folder ([flag.ts:21-24](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/schema/src/config/flag.ts#L21-L24)).
- **zWork** ships `skill-creator` but filters it out of paperwork runs as a specialist skill. There is no tool for the agent to save a workflow as a skill, and no record of which skills get used.

### 1.7 Install safety and updates

- **The skills CLI** checks a skill before installing it ([telemetry.ts:4, 80-125](https://github.com/vercel-labs/skills/blob/v1.9.1/src/telemetry.ts#L80-L125)).
  - It asks the skills.sh audit endpoint for partner risk ratings, from `safe` to `critical`.
  - The lookup times out after 3 seconds, returns nothing on any error, and is skipped when telemetry is off.
- **The CLI also handles updates** ([README:49-50, 87-106](https://github.com/vercel-labs/skills/blob/v1.9.1/README.md#lock-file-content-hash)).
  - It has `check` and `update` commands.
  - `skills-lock.json` v2 stores a `computedHash` per skill.
  - The README publishes the hash recipe with test vectors: sorted paths, CRLF changed to LF, one SHA-256 over everything.
- **Hermes's `skills_guard`** runs a regex scan with trust tiers: built-in, trusted repos and community. Community skills with findings are blocked unless the user forces the install ([skills_guard.py:1-8](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/skills_guard.py#L1-L8)).
- **zWork** has some checks already ([`skills_store.rs:27-28, 251, 387`](../../sidecar-rust/src/skills_store.rs)):
  - safe paths;
  - a 5 MB / 200-file limit;
  - a count of scripts;
  - a `.zwork-source.json` that records id, URL, hash, licence and date.
  - It has no risk lookup and no update check. It already stores a hash, so an update check is mostly a comparison.

## 2. Doing more: connectors, office work and code execution

### 2.1 Many connectors without loading them all

- **Claude Code** turns MCP tool search on by default ([docs](https://code.claude.com/docs/en/mcp)).
  - Only tool names and server instructions load at start.
  - A tool or a whole server can opt out with `alwaysLoad`.
  - Descriptions are cut at 4,096 characters for tools loaded at start, and 16,384 for tools found by search.
  - It relies on the provider's tool-search support, so it is not available on every gateway ([docs](https://code.claude.com/docs/en/mcp)).
- **Codex** does the search itself ([tool_search.rs:14-17](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/core/src/tools/handlers/tool_search.rs#L14-L17)).
  - It ranks deferred tools with the `bm25` crate and returns 8 by default ([tool_discovery.rs:7](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/tools/src/tool_discovery.rs#L7)).
  - MCP tools are deferred only when the model supports search ([mcp_tool_exposure.rs:155-159](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/core/src/mcp_tool_exposure.rs#L155-L159)).
  - Found tools come back as a `tool_search_output` item that carries their definitions ([models.rs:944-950](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/protocol/src/models.rs#L944-L950)). That item is an OpenAI Responses feature.
  - So the ranking ports to zWork. The way tools are added does not, because GLM and DeepSeek use chat-completions tool lists.
- **Composio sessions** give the agent a few meta tools by default, such as `COMPOSIO_SEARCH_TOOLS` and `COMPOSIO_MANAGE_CONNECTIONS`, plus a remote workbench ([sessions.md](https://docs.composio.dev/docs/sessions.md)). The full catalog is never loaded, and Composio suggests preloading fewer than 20 tools ([loading-tools.md](https://docs.composio.dev/docs/sessions/loading-tools.md)).
- **zWork already does this for Composio.**
  - `UseAppTool` keeps each app's actions switched off until the model asks for that app. The code comment estimates the schemas at about 70k tokens ([`harness_turn.rs:429-510, 2055`](../../sidecar-rust/src/agent/harness_turn.rs)).
  - User-added MCP servers are all loaded ([`harness_turn.rs:2075-2083`](../../sidecar-rust/src/agent/harness_turn.rs)). Each tool may carry a description of up to 4,000 characters ([`mcp/tool.rs:13`](../../sidecar-rust/src/connectors/mcp/tool.rs)).
  - A plugin like `small-business`, with a dozen or more servers, would add all of them to every call.

### 2.2 Code execution to save tokens

- **Anthropic's approach** has the agent write code that calls MCP tools as functions, so the raw data never enters the context. Its example drops from 150,000 to 2,000 tokens (**self-reported**, [post](https://www.anthropic.com/engineering/code-execution-with-mcp)).
- **Cloudflare** turns MCP tools into a TypeScript API and runs the code in isolates ([post](https://blog.cloudflare.com/code-mode/)).
- **Claude Code** has a Code Mode ([docs](https://code.claude.com/docs/en/code-mode)). Recent changelog entries are mostly fixes to it. I found no published savings figure for it **(unverified)**.
- **opencode's Code Mode** is a small interpreter for a JavaScript-like language, psychoscript ([README](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/codemode/README.md)).
  - Programs have no network, file or process access. They can only call tools the host provides.
  - The host limits time, tool calls and output size.
- **Hermes `execute_code`** runs Python ([code_execution_tool.py:40-48](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/code_execution_tool.py#L40-L48)).
  - It allows 7 tools.
  - It is capped at 50 tool calls, 300 seconds and 50 KB of output.
- **Codex** has a `code_mode` feature, still marked as under development.
- **Composio's remote workbench** runs code in Composio's own sandbox, next to the tool results ([sandbox-settings.md](https://docs.composio.dev/docs/sessions/sandbox-settings.md)).
- **zWork** has no code mode. It does have `bash` and a managed Python 3.12 runtime with office libraries in `~/.zwork/runtime` ([`runtime.rs`](../../sidecar-rust/src/runtime.rs)).
  - An interpreter-style design is the one that suits a signed binary and the approval gate.
  - Each tool call inside a script would still pass `GatedTool`, the same check a direct call goes through.
  - Pure-Rust script engines exist, such as [Boa](https://github.com/boa-dev/boa) for JavaScript and [Rhai](https://github.com/rhaiscript/rhai). Nobody above uses them for this, so that choice is my proposal, not a finding.

### 2.3 Browser and desktop

- [agent-browser](https://github.com/vercel-labs/agent-browser/tree/v0.45.0) (`v0.45.0`) is a Rust CLI that returns compact page snapshots with element references.
- zWork already has its own browser bridge and CuaDriver. [desktop-control-and-omp.md](desktop-control-and-omp.md) covers that ground, so this note doesn't rank browser tools.

## 3. Memory as tools and plugins (only what's new)

- **Hermes `memory`** supports `add`, `replace`, `remove` and `patch` ([memory_tool.py:108-115](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/memory_tool.py#L108-L115); [docs](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)).
  - zWork copied Hermes's size limits: 2,200 characters for memory and 1,375 for the user profile (`memory.rs:7-8`).
  - But zWork's `save_memory` only appends ([`tools/mod.rs:418, 873`](../../sidecar-rust/src/tools/mod.rs)). Its `replace` and `remove` functions have no callers (`memory.rs:200, 235`). Once a file is full, saves fail (F13 in the context audit).
- **Hermes `session_search`** uses SQLite FTS5 to search past sessions. It removes duplicates by session lineage and fills in full detail only for the top match. It makes no model calls and returns real stored messages ([session_search_tool.py:1-10](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/session_search_tool.py#L1-L10)).
- **opencode's `sqlite_fts` flag** builds an SQLite full-text index of session titles and messages in the background. It adds `opencode.session.search` and `opencode.session.read` tools ([flag.ts:31-32](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/schema/src/config/flag.ts#L31-L32); [session-search.ts](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/core/src/tool/plugin/session-search.ts)). It is off in release builds.
- **Claude Code auto memory** keeps a `MEMORY.md` index with one line per memory, plus one file per topic ([docs](https://code.claude.com/docs/en/memory)).
  - Only the first 200 lines or 25 KB of the index load at start.
  - Topic files are read when needed.
- **Codex memories** run as two background jobs ([memories.rs:23-24](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/state/src/runtime/memories.rs#L23-L24); [write/lib.rs](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/memories/write/src/lib.rs)):
  - stage 1 pulls notes out of each chat;
  - phase 2 merges them into one store.
  - The model gets `list`, `read`, `search` and `add_ad_hoc_note` tools.
  - The summary placed in its instructions is capped at 2,500 tokens ([ext/memories/src/lib.rs:9-21](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/ext/memories/src/lib.rs#L9-L21)).
- **Anthropic's `productivity` plugin** does memory with a skill alone, `memory-management`, and no special tool ([folder](https://github.com/anthropics/knowledge-work-plugins/tree/5e504ae/productivity/skills/memory-management)).
- **zWork** stores chats as JSON files ([`chatstore.rs`](../../sidecar-rust/src/chatstore.rs)) and has no way to search them.
  - It already bundles SQLite through `rusqlite` 0.31 with the `bundled` feature ([`Cargo.toml`](../../sidecar-rust/Cargo.toml)), and `harness/session/sqlite.rs` uses it.
  - The bundled build of `libsqlite3-sys` 0.28.0 turns on FTS5 (its `build.rs`, line 129, in the local cargo registry). Past-chat search needs no new dependency.

## 4. Efficiency add-ons

- **Save big results to a file and send a preview.**
  - Hermes stores any tool result over 100,000 characters in a file, and any MCP result over 50,000. The model gets a 1,500-character preview and the path. A whole turn's results are capped at 200,000 characters ([budget_config.py:13-20](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/budget_config.py#L13-L20); [tool_result_storage.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/tool_result_storage.py)).
  - zWork already has this helper: `truncate_or_spill` ([`harness/tools/truncate.rs:228`](../../sidecar-rust/src/harness/tools/truncate.rs)). `web_fetch` and `doc_extract` use it.
  - MCP results don't. They use `truncate_head` and throw the rest away ([`connectors/mcp/tool.rs:193-206`](../../sidecar-rust/src/connectors/mcp/tool.rs)).
- **Shape results before the model sees them.**
  - zWork's Composio layer already shapes some results: email lists and single messages are cut down, and the result is capped at 8,000 ([`composio.rs:699, 950, 1036`](../../sidecar-rust/src/connectors/composio.rs)).
  - I found no equivalent in the other harnesses for office apps. This is a zWork strength to extend to MCP results.
- **Caching.**
  - DeepSeek caches repeated prompt prefixes automatically ([guide](https://api-docs.deepseek.com/guides/kv_cache)).
  - zWork already sorts its tool list so the order stays fixed ([`harness_turn.rs:2083`](../../sidecar-rust/src/agent/harness_turn.rs)).
  - Any search-and-load design (2.1) adds tools mid-chat, which costs one cache miss each time. Tools should therefore stay on for the rest of the chat once added, the way `use_app` already works.
- **Cheaper sub-agents.**
  - Hermes child agents use the parent's model unless the user pins `delegation.provider` or `delegation.model` ([delegate_tool.py:804](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/delegate_tool.py#L804)).
  - Claude Code subagents take a `model` field ([docs](https://code.claude.com/docs/en/sub-agents.md)).
  - zWork's router already has a flash tier. Pinning simple sub-tasks (reading, sorting, extracting) to it is a settings change, not a new add-on.
- **Strict structured outputs** on GLM 5.3 and DeepSeek v4 **(unverified)**. DeepSeek's function-calling page returned 404 when I checked.

## 5. MCP `2026-07-28`

- **Versions are now negotiated per request** ([versioning.mdx](https://github.com/modelcontextprotocol/modelcontextprotocol/blob/1f91d49/docs/specification/2026-07-28/basic/versioning.mdx)).
  - "Modern" versions put the version in each request's `_meta` and in an HTTP header.
  - "Legacy" versions (`2025-11-25` and earlier) use the `initialize` handshake.
  - A server that doesn't support a requested version replies with error `-32022` and a list of the versions it supports.
  - Servers must implement `server/discover`.
  - A client that talks to both kinds probes the server and falls back to legacy on an unknown error. It caches the answer per server.
- **zWork is legacy only.** It sends `initialize` with `2025-06-18` and keeps `Mcp-Session-Id` ([`transport.rs:28, 317`](../../sidecar-rust/src/connectors/mcp/transport.rs)).
  - That still works with servers that support both kinds.
  - It would fail on a server that supports only the new kind. How many popular servers are like that is **(unverified)**.
- **New official extensions** include Skills (1.5) and [MCP Apps](https://github.com/modelcontextprotocol/ext-apps), which lets a server show its own interface in the chat. zWork supports neither.

## 6. Secondary areas

These are short because earlier notes cover them. The new evidence for each is listed.

- **Context.**
  - Compaction still uses a summary prompt written for coding (F14; [README](README.md) fix plan item 7).
  - Old tool output should be cleared in batches so the cache breaks rarely (fix plan item 14).
  - Nothing new from this round changes those plans.
- **Loop control.**
  - zWork's harness has all 11 of pi's hook points ([`harness/runtime/hooks.rs:24-37`](../../sidecar-rust/src/harness/runtime/hooks.rs)), but the bridge only uses `before_tool` and `after_tool` ([`harness_turn.rs:1140, 1170`](../../sidecar-rust/src/agent/harness_turn.rs)).
  - `before_run_end` is the natural place for a "did you check your work, are the to-dos done" gate. Today that check is only a line in the prompt (`66636d9`).
  - The 80-step cap is still never shown to the model ([`harness_turn.rs:45`](../../sidecar-rust/src/agent/harness_turn.rs); M1).
- **Evals.**
  - Anthropic suggests starting with 20–50 tasks taken from real failures, grading the outcome rather than the path, and reading transcripts ([post](https://www.anthropic.com/engineering/demystifying-evals-for-ai-agents)).
  - It distinguishes pass@k (at least one of k tries succeeds) from pass^k (all k succeed). pass^k is the one that matters for a job a user repeats every month.
  - zWork's lite bench has 17 tasks. Each add-on below should come with one bench task that uses it, such as a skill from the small-business bundle on a CSV, or a past-chat lookup.

## What zWork should adopt

Ranked by value to an office user, weighed against cost. "Fit" means two things:

- **Binary:** does it fit a signed single-binary Rust sidecar?
- **Users:** does it ask non-technical users to install or set up anything?

### 1. Search-and-load for user MCP servers

- **What.** Do for MCP servers what `use_app` does for Composio.
  - List each server's name and instructions only.
  - Give the model one search tool that ranks tools by name and description (BM25) and switches on the top few.
  - Once switched on, a tool stays on for the chat. Small servers can stay always-on.
- **Who.**
  - Codex ranks on the client side ([tool_search.rs](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/core/src/tools/handlers/tool_search.rs#L14-L17)).
  - Claude Code ([docs](https://code.claude.com/docs/en/mcp)) and Composio ([docs](https://docs.composio.dev/docs/sessions/loading-tools.md)) both use search.
- **Evidence.** Strong. Three independent shipping implementations, plus the existing note's tool-count research.
- **zWork files.** `sidecar-rust/src/agent/harness_turn.rs` (around 429–510 and 2075–2083) and `sidecar-rust/src/connectors/mcp/mod.rs`.
- **Size.** M.
- **Already?** Composio only.
- **Fit.**
  - Binary: pure Rust. The `bm25` crate Codex uses, or a 50-line scorer.
  - Users: invisible to them.
- **Why first.** It is what makes items 2 and 8 affordable.

### 2. An office pack built from plugins

- **What.** Read plugin folders (`.claude-plugin/plugin.json`, Open Plugins `plugin.json`, Codex's `.codex-plugin`), not just single skills.
  - Install a plugin's skills together, router included.
  - Show its connectors as suggestions, mapped to Composio apps where the same app exists.
  - Ship Anthropic's `small-business` plugin, and the finance parts of `finance`, as a one-click "Office pack" on the Skills page.
  - Show each plugin's always-on token cost before install, the way Claude Code does.
- **Who.**
  - Claude Code ([plugins](https://code.claude.com/docs/en/plugins.md)) and Codex, which reads Claude manifests ([protocol.rs](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/exec-server-protocol/src/protocol.rs#L56-L60)).
  - Goose ([open_plugins.rs](https://github.com/block/goose/blob/v1.61.1/crates/goose/src/plugins/formats/open_plugins.rs)).
  - The content is Anthropic's [knowledge-work-plugins](https://github.com/anthropics/knowledge-work-plugins/tree/5e504ae/small-business).
- **Evidence.**
  - Strong that the format is shared.
  - Medium that the skills work well on GLM and DeepSeek. They were written for Claude and need a bench pass.
- **zWork files.**
  - `sidecar-rust/src/skills_store.rs`: plugin download, `OFFICE_SHELF`.
  - `sidecar-rust/src/connectors/mcp/config.rs`: reading `.mcp.json`.
  - `sidecar-rust/src/skills.rs`: list grouping.
  - `app/src/components/SkillsPage.tsx`.
- **Size.** M. MCP OAuth for the hosted servers is a separate L.
- **Already?** One skill from the pack is on the shelf.
- **Fit.**
  - Binary: plain files.
  - Users: one click. They should never have to understand "plugin" or "MCP".
  - Licence: Apache-2.0 allows bundling with notice.

### 3. Past-chat search, and memory that can be edited

- **What.**
  - A `search_chats` tool over an FTS5 index of the chat store, updated when a chat is saved. "What did I send the landlord in March?" should work.
  - Extend `save_memory` with `replace` and `remove`, wiring the functions that already exist.
- **Who.**
  - Hermes, for both ([session_search_tool.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/session_search_tool.py), [memory_tool.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/memory_tool.py#L108-L115)).
  - Codex has `memories.search` ([lib.rs](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/ext/memories/src/lib.rs#L9-L21)).
  - opencode has session search behind its `sqlite_fts` flag ([flag.ts:31-32](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/schema/src/config/flag.ts#L31-L32)).
- **Evidence.** Medium. Three harnesses build it (one behind a flag), but none publish task-level gains.
- **zWork files.** `sidecar-rust/src/chatstore.rs`, `sidecar-rust/src/memory.rs` (200, 235), and `sidecar-rust/src/tools/mod.rs` (418, 873).
- **Size.** S for memory edits, M for search.
- **Already?** Built on 2026-11-29. `save_memory` takes `action: replace|remove` (8c1c78b), and `search_chats` reads the chat files directly instead of keeping an FTS5 index (24af7c5). A typical folder of a few dozen chats scans in milliseconds; move to FTS5 if people keep thousands.
- **Fit.**
  - Binary: FTS5 is already compiled into the bundled SQLite.
  - Users: nothing to set up.

### 4. Big connector results go to a file, not the bin

- **What.**
  - Swap `truncate_head` for the existing `truncate_or_spill` in the MCP result path, so the model gets a preview plus a path it can `read`.
  - Do the same for Composio results above the 8,000 cap.
- **Who.** Hermes ([budget_config.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/budget_config.py#L13-L20)). zWork's own `web_fetch` and `bash` already work this way.
- **Evidence.** Strong. It removes a silent data loss.
- **zWork files.** `sidecar-rust/src/connectors/mcp/tool.rs:193-206` and `sidecar-rust/src/connectors/composio.rs:950`.
- **Size.** S.
- **Already?** Built on 2026-11-29 (847212d). MCP and Composio results now spill to a file the agent can `read`.
- **Fit.** Pure Rust and invisible to users.

### 5. Safer skill installs, and updates

- **What.**
  - Before install, show the skills.sh partner risk rating. Use the same audit endpoint the CLI uses, with a 3-second timeout, and never block on failure.
  - Add a plain-language scan: flag scripts that touch the network, credentials or other agents' config.
  - Add "Update available" by comparing the stored hash with the source, using the published `computedHash` recipe so hashes match the CLI's.
- **Who.**
  - The skills CLI ([telemetry.ts](https://github.com/vercel-labs/skills/blob/v1.9.1/src/telemetry.ts#L80-L125), [README](https://github.com/vercel-labs/skills/blob/v1.9.1/README.md)).
  - Hermes ([skills_guard.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/skills_guard.py)).
- **Evidence.** Medium. These are good practices, but the audit data's quality is the vendor's.
- **zWork files.** `sidecar-rust/src/skills_store.rs` (`check` 258, `install` 427, `SOURCE_FILE`) and `SkillsPage.tsx`.
- **Size.** S.
- **Already?** Path checks, size limits and a stored hash.
- **Fit.**
  - Binary: Rust (`sha2` and `regex`).
  - Users: one badge and one button.

### 6. Load skills in parts, and slim the bundled ones

- **What.**
  - `read_skill("name")` returns the body plus a list of the skill's files and sections. `read_skill("name/reference.md")` returns one file.
  - Split `uiux-pro-max`, `skill-creator` and `claude-api` so their bodies fit the spec's 5,000-token guide.
- **Who.** The Agent Skills spec ([spec](https://agentskills.io/specification)) and Goose ([operation.rs](https://github.com/block/goose/blob/v1.61.1/crates/oi-kit-agent/src/skills/operation.rs#L96-L147)).
- **Evidence.** Medium. It is in the spec. The measured gain in zWork depends on how often those skills load.
- **zWork files.** `sidecar-rust/src/skills.rs:89-105`, `sidecar-rust/src/tools/mod.rs:222`, and `app/src-tauri/zWork-Skills/`.
- **Size.** S.
- **Already?** No. This is fix plan item 2 in the [README](README.md), still open.
- **Fit.** Pure Rust, invisible to users.

### 7. Skills the agent writes, with the user's OK

- **What.**
  - After a task the user is likely to repeat (an invoice batch, a monthly report), offer to save it as a skill.
  - The draft is staged. The user approves it on the Skills page.
  - Track when each skill was last used. A background tidy-up (in `scheduler.rs`) marks agent-made skills stale after weeks unused, and never touches pinned or installed ones.
- **Who.**
  - Hermes `skill_manage`, background review and curator ([skill_manager_tool.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/skill_manager_tool.py#L670-L690), [background_review.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/agent/background_review.py#L1-L6), [curator.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/agent/curator.py#L42-L46)).
  - Codex memory consolidation ([consolidation.md](https://github.com/openai/codex/blob/rust-v0.172.0/codex-rs/memories/write/templates/memories/consolidation.md#L30)).
  - opencode `home_memory` ([home-memory.ts](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/core/src/plugin/home-memory.ts#L14-L17)).
- **Evidence.**
  - Medium on demand: three harnesses ship it, two of them behind flags.
  - Weak on measured gains: none were published.
- **zWork files.** `sidecar-rust/src/skills.rs`, `sidecar-rust/src/tools/mod.rs` (new `save_skill`), `sidecar-rust/src/scheduler.rs` and `SkillsPage.tsx`.
- **Size.** M–L.
- **Already?** No.
- **Fit.**
  - Binary: plain files.
  - Users: the offer must be in plain words ("Save this as a routine?"). It ties directly to zWork's recurring-paperwork positioning.

### 8. A dual-era MCP client, then skills from MCP servers

- **What.**
  - Add the `2026-07-28` path: probe with `server/discover` (stdio) or a modern request (HTTP), fall back to `initialize`, and retry on `-32022`. Cache the answer per server.
  - Then read the Skills extension's resources into the skill list, marked by server.
- **Who.**
  - The MCP spec ([versioning.mdx](https://github.com/modelcontextprotocol/modelcontextprotocol/blob/1f91d49/docs/specification/2026-07-28/basic/versioning.mdx)) and [ext-skills](https://github.com/modelcontextprotocol/ext-skills/tree/ba23984).
  - Claude Code 2.1.332 ([CHANGELOG](https://github.com/anthropics/claude-code/blob/v2.1.332/CHANGELOG.md)).
- **Evidence.**
  - Strong that the spec changed.
  - Unverified how soon servers stop supporting the old handshake.
- **zWork files.** `sidecar-rust/src/connectors/mcp/transport.rs` (28, 317) and `sidecar-rust/src/connectors/mcp/mod.rs`.
- **Size.** M.
- **Already?** Legacy only.
- **Fit.** Pure Rust and invisible to users.

### 9. A safe scripting tool for bulk connector data

- **What.**
  - One tool that runs a short script, which can call only zWork's own tools: loop over 200 invoices, sum a column, return a table.
  - Every tool call inside the script still goes through `GatedTool` approval.
  - Use an embedded interpreter, not system Python.
- **Who.**
  - opencode ([codemode README](https://github.com/anomalyco/opencode/blob/v2.4.2/packages/codemode/README.md)).
  - Anthropic ([post](https://www.anthropic.com/engineering/code-execution-with-mcp), **self-reported** 98% saving).
  - Cloudflare ([post](https://blog.cloudflare.com/code-mode/)), Hermes ([code_execution_tool.py](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/code_execution_tool.py#L40-L48)) and Claude Code ([docs](https://code.claude.com/docs/en/code-mode)).
- **Evidence.**
  - Medium on tokens.
  - Unknown on whether GLM and DeepSeek write such scripts reliably. Bench it first.
- **zWork files.** A new `sidecar-rust/src/tools/script.rs`, plus `harness_turn.rs` for registration.
- **Size.** L.
- **Already?** No. `bash` with the managed Python runtime covers some of it, but outside the approval gate.
- **Fit.**
  - Binary: Boa or Rhai embed in Rust. That is a proposal, untested here.
  - Users: invisible, except for approvals.

### 10. Cheaper sub-agents

- **What.** Let `spawn_agent` and compaction-free side tasks run on the router's flash tier by default, with a setting to change it.
- **Who.** Hermes ([delegate_tool.py:804](https://github.com/NousResearch/hermes-agent/blob/v0.23.5/tools/delegate_tool.py#L804)) and Claude Code ([sub-agents](https://code.claude.com/docs/en/sub-agents.md)).
- **Evidence.**
  - Medium.
  - The earlier note found a smaller summarizer hurt scores, so keep compaction on the main model.
- **zWork files.** `sidecar-rust/src/tools/mod.rs` (`spawn_agent`) and `sidecar-rust/src/settings.rs`.
- **Size.** S.
- **Already?** No.
- **Fit.** Settings only.

### 11. Loop and check add-ons (secondary)

- Use the `before_run_end` hook to refuse "done" while to-dos are open or nothing was checked ([`harness/runtime/hooks.rs`](../../sidecar-rust/src/harness/runtime/hooks.rs)). S.
- Show steps left to the model (M1). S.
- An office compaction template (F14). S.
- One bench task per add-on, graded pass^k ([Anthropic](https://www.anthropic.com/engineering/demystifying-evals-for-ai-agents)). M.

### Beyond the Skills page and the Composio storefront

What zWork's two existing add-on surfaces don't yet offer:

- whole plugins (item 2);
- a cost badge per add-on (item 2);
- risk ratings and updates (item 5);
- skills from MCP servers (item 8);
- skills the agent writes (item 7);
- search over user MCP tools (item 1);
- MCP OAuth sign-in, so hosted servers work without pasting tokens (part of item 2).

## Not verified

- Whether GLM 5.3 and DeepSeek v4 support strict structured outputs for tool calls. DeepSeek's function-calling doc page returned 404.
- How many popular MCP servers support only `2026-07-28` and would reject zWork's `initialize`.
- Whether the hosted servers in `small-business/.mcp.json` need OAuth, server by server.
- Token figures for Composio's meta-tool sessions. Composio publishes none that I found.
- Any savings figure for Claude Code's Code Mode. None is published. Anthropic's 150,000 → 2,000 example is **self-reported** and comes from a separate post.
- How far Codex's BM25 skill selector has rolled out, and the stage of its `code_mode` feature beyond its "under development" label.
- How well the knowledge-work skills perform on GLM or DeepSeek. They were written for Claude.
- The Hermes curator docs page also mentions 90 days. In the source, 30 days is the archive cutoff, and 90 appears to be how long sessions are kept. I used the source.
- Which partners supply the skills.sh risk ratings. The CLI code shows only the rating levels.
- The token counts for bundled skills are estimates at about 4 characters per token.
- Who maintains the "Agent Plugins v1" manifest schema that Codex accepts (`agent-plugins.org`). I did not read it.
- Publication dates of the Anthropic and Cloudflare posts. I left them out.

## Sources

Source code (pinned):

- Codex `rust-v0.172.0` (`3d86e43`, 2026-11-23): https://github.com/openai/codex/tree/rust-v0.172.0. Files cited: `codex-rs/ext/skills/src/render.rs`, `ext/skills/src/dynamic_skill_selector/`, `core/src/tools/handlers/tool_search.rs`, `tools/src/tool_discovery.rs`, `core/src/mcp_tool_exposure.rs`, `protocol/src/models.rs`, `exec-server-protocol/src/protocol.rs`, `utils/plugins/src/plugin_namespace.rs`, `ext/memories/src/lib.rs`, `state/src/runtime/memories.rs`, `memories/write/src/lib.rs`, `memories/write/templates/memories/consolidation.md`.
- Hermes Agent `v0.23.5` (`a428f53`, 2026-11-27): https://github.com/NousResearch/hermes-agent/tree/v0.23.5. Files cited: `agent/curator.py`, `agent/background_review.py`, `agent/agent_init.py`, `tools/skill_manager_tool.py`, `tools/skills_guard.py`, `tools/memory_tool.py`, `tools/session_search_tool.py`, `tools/code_execution_tool.py`, `tools/tool_result_storage.py`, `tools/budget_config.py`, `tools/delegate_tool.py`.
- opencode `v2.4.2` (`fc31a48`, 2026-11-25): https://github.com/anomalyco/opencode/tree/v2.4.2. Files cited: `packages/codemode/README.md`, `packages/core/src/plugin/home-memory.ts`, `packages/core/src/plugin/mcp-skill.ts`, `packages/core/src/flag/resolve.ts`, `packages/schema/src/config/flag.ts`, `packages/core/src/tool/plugin/session-search.ts`.
- Goose `v1.61.1` (`66a0e6c`, 2026-11-26): https://github.com/block/goose/tree/v1.61.1. Files cited: `crates/oi-kit-agent/src/skills/operation.rs`, `crates/goose/src/plugins/formats/open_plugins.rs`, `crates/goose/src/plugins/formats/gemini.rs`, `crates/goose-cli/src/commands/plugin.rs`.
- skills CLI `v1.9.1` (`e7fd0e9`, 2026-11-27): https://github.com/vercel-labs/skills/tree/v1.9.1. Files cited: `README.md`, `src/telemetry.ts`.
- anthropics/knowledge-work-plugins (`5e504ae`, 2026-11-23, Apache-2.0): https://github.com/anthropics/knowledge-work-plugins/tree/5e504ae.
- agent-browser `v0.45.0`: https://github.com/vercel-labs/agent-browser/tree/v0.45.0.

Specs and changelogs:

- Agent Skills specification (repo HEAD `83021e2`): https://agentskills.io/specification
- MCP `2026-07-28` versioning, spec repo at `1f91d49`: https://github.com/modelcontextprotocol/modelcontextprotocol/blob/1f91d49/docs/specification/2026-07-28/basic/versioning.mdx
- MCP Skills extension (`ba23984`): https://github.com/modelcontextprotocol/ext-skills/tree/ba23984
- MCP Apps extension: https://github.com/modelcontextprotocol/ext-apps
- Claude Code CHANGELOG at `v2.1.332`: https://github.com/anthropics/claude-code/blob/v2.1.332/CHANGELOG.md

Official docs (read 2026-11-28 and 2026-11-29):

- Claude Code: [MCP and tool search](https://code.claude.com/docs/en/mcp), [plugins](https://code.claude.com/docs/en/plugins.md), [installing plugins and context cost](https://code.claude.com/docs/en/plugins/install.md), [memory](https://code.claude.com/docs/en/memory), [Code Mode](https://code.claude.com/docs/en/code-mode), [sub-agents](https://code.claude.com/docs/en/sub-agents.md)
- Codex and ChatGPT plugins: https://learn.chatgpt.com/docs/plugins.md
- Composio: [sessions](https://docs.composio.dev/docs/sessions.md), [loading tools](https://docs.composio.dev/docs/sessions/loading-tools.md), [sandbox settings](https://docs.composio.dev/docs/sessions/sandbox-settings.md)
- Hermes: [skills](https://hermes-agent.nousresearch.com/docs/user-guide/features/skills), [memory](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory), [curator](https://hermes-agent.nousresearch.com/docs/user-guide/features/curator)
- DeepSeek context caching: https://api-docs.deepseek.com/guides/kv_cache

First-party engineering posts:

- Anthropic, "Code execution with MCP": https://www.anthropic.com/engineering/code-execution-with-mcp
- Anthropic, "Equipping agents for the real world with Agent Skills": https://www.anthropic.com/engineering/equipping-agents-for-the-real-world-with-agent-skills
- Anthropic, "Demystifying evals for AI agents": https://www.anthropic.com/engineering/demystifying-evals-for-ai-agents
- Cloudflare, "Code Mode": https://blog.cloudflare.com/code-mode/

zWork (read-only, `f5f16d2` on `site/redesign`):

- `sidecar-rust/src/skills.rs`, `skills_store.rs`, `memory.rs`, `chatstore.rs`, `runtime.rs`, `settings.rs`, `tools/mod.rs`
- `sidecar-rust/src/agent/harness_turn.rs`
- `sidecar-rust/src/connectors/composio.rs`, `connectors/mcp/{config,transport,tool,mod}.rs`
- `sidecar-rust/src/harness/skills.rs`, `harness/tools/truncate.rs`, `harness/runtime/hooks.rs`
- `sidecar-rust/Cargo.toml`
- `app/src-tauri/zWork-Skills/`
