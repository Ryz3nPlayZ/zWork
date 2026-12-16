# Memory for zWork: what to build next

> Line references to `memory.rs` describe the old single-file memory at commit 7541954. It is now the `sidecar-rust/src/memory/` folder (see [docs/MEMORY.md](../MEMORY.md)).

Date: 2026-12-06. This note covers what zWork remembers today, how other products do memory, and what zWork should build. It is research only; no code changed.

**Update, 2026-12-07:** the owner decided to build on an open-source memory project rather than write one. [Section 4](#4-pick-build-on-ai-memory) names it. The half-built memory is switched off in [pull request 210](https://github.com/Ryz3nPlayZ/zWork/pull/210), so section 1 describes the code before that.

It builds on [agent-memory-and-token-efficiency.md](agent-memory-and-token-efficiency.md) (2026-11-21), which surveys open-source memory methods. Two of that note's findings are fixed since: `save_memory` can now replace and remove, and the clock moved out of the system prompt.

## 1. What zWork has today

Paths are under `sidecar-rust/src` unless they start with `app/`. Read at `ab75093` (main) and `927d8ca` (`site/redesign`). Token figures use zWork's own estimate of 4 characters per token ([`harness/estimate.rs`](../../sidecar-rust/src/harness/estimate.rs)).

### The stores

| Store | Who writes it | Cap | When the model sees it | Where the user sees it |
|---|---|---|---|---|
| `memories/USER.md`: facts about the user | `save_memory`, `target=user` | 1,375 chars | Every request | **Nowhere** |
| `memories/MEMORY.md`: everything else | `save_memory`, or the user in Settings | 2,200 chars (not checked on user edits) | Every request | Settings → Memory, one text box |
| `memories/task_<id>.md`: notes per scheduled task | `save_memory`, `target=task`, during a run | 1,500 chars | That task's runs | **Nowhere** |
| `zwork.md`: onboarding answers | Onboarding | None | Every request | **Nowhere** (no screen calls its editor) |
| Project `context.md`: instructions | The user | None | Chats in that project | Project page |
| Project `project_memory.md`, `timeline.md` | **Nothing writes them** | None | Chats in that project (`project_memory.md` only) | Project page, "What zWork remembers" |
| Past chats | The app | None | Only if the model calls `search_chats` | The chat list |
| Profile (`site/redesign` only) | The user | 80 chars for the name, 1,500 for each of three other fields | Every request | Settings → Profile |

Sources: caps and format `memory.rs:6-11`; Settings route [`server.rs:1511-1530`](../../sidecar-rust/src/server.rs); onboarding writes `zwork.md` [`server.rs:1066-1144`](../../sidecar-rust/src/server.rs); the app has `getUserMd`/`putUserMd` in `app/src/lib/api.ts` and no component that calls them; project files [`agent/harness_turn.rs:1912-1945`](../../sidecar-rust/src/agent/harness_turn.rs), [`server.rs:1738-1760`](../../sidecar-rust/src/server.rs); the project panel is `app/src/components/ProjectView.tsx:689`; Profile is commit `baea54e`.

### How facts get written

- **In a normal chat, only on request.** The prompt says "Save only what the user asked you to keep" ([`settings.rs:271-285`](../../sidecar-rust/src/settings.rs)). Settings tells the user the same.
- **In a scheduled run, automatically.** The run brief tells the model to save durable findings to the task's notes ([`scheduler.rs:269-280`](../../sidecar-rust/src/scheduler.rs)). Those notes can quote mail and web pages, so they are given back as data, not instructions ([`scheduler.rs:249-258`](../../sidecar-rust/src/scheduler.rs)). The user cannot read or delete them, short of deleting the task.
- **Edits.** `save_memory` takes `add`, `replace` and `remove`. `replace` and `remove` need a piece of text that matches exactly one entry (`memory.rs:203-266`).
- **Task notes** can only be written from the task's latest run chat, matched by `last_chat_id` ([`tools/mod.rs:919-940`](../../sidecar-rust/src/tools/mod.rs)).
- **Nothing records** when a fact was saved, from which chat, or what it replaced. Writes overwrite the file, with no undo.

### How past chats are found

`search_chats` reads every chat file on each call. All query words must appear; title matches count triple, then newer chats win; it returns up to three short excerpts per chat, and can load one chat in full ([`chatstore.rs:321-420`](../../sidecar-rust/src/chatstore.rs), [`tools/mod.rs:881-912`](../../sidecar-rust/src/tools/mod.rs)). It searches user and assistant text only, so not file contents or tool results. It searches every chat, whatever its project.

### What it costs

| Part | Size | Tokens |
|---|---|---|
| `save_memory` and `search_chats` tool schemas | about 2,000 chars | about 500 |
| Memory rules in the system prompt | about 1,050 chars | about 260 |
| `USER.md` + `MEMORY.md`, full | 3,575 chars | about 900 |
| **Total, worst case, on every model call** | | **about 1,650** |
| Task notes, full (scheduled runs) | 1,500 chars | about 375 |
| Redesign profile, full | about 4,600 chars | about 1,150 |
| `zwork.md`, project instructions | no cap | no limit |

A run's first call averages 37k tokens ([ROUTER-COST-2026-11.md](../ROUTER-COST-2026-11.md)), so 1,650 tokens is about 4%. At list prices in `cloud-src/api/src/main.rs` (`estimate_cost`), 1,000 uncached calls carrying it cost about $0.06 on DeepSeek Flash ($0.035 per million) and $0.72 on MiMo Pro ($0.435). Cached calls cost less. **Memory in the prompt is cheap at today's caps. It stops being cheap if the caps go.**

The system prompt is otherwise identical all day, so a prompt cache can reuse it. A save changes it, which costs one cache miss on the next message.

### Problems found while reading

1. **Facts about the user are invisible.** The prompt sends "job, preferences, habits, goals" to `USER.md`, and no screen shows that file. The redesigned Memory section shows only `MEMORY.md` too.
2. **Projects have no memory.** `save_memory` has no project target, so a fact learned in one client's project goes into global memory and shows up in every other project. The project page has a "What zWork remembers" panel that nothing fills.
3. **Editing in Settings can break forgetting.** Entries are separated by a `§` line. Text a user types without it counts as one entry, so a later `remove` that matches one line deletes all of it. The redesign's hint says "One per line", which is not how the file is read.
4. **Old memory can disappear.** Entries from the old `~/.zwork/memory.md` are read only while `MEMORY.md` is empty (`memory.rs:83-96`). The first new save hides them all.
5. **Three places describe the user** once the redesign lands: `zwork.md`, the Profile and `USER.md`. Nothing keeps them in step.
6. **Failed saves look like successes** to the app: the tool returns `Ok("Could not save memory: …")`.
7. **A full file is a dead end** for the user: saves fail until something is removed, and the user may not be able to see what is in it (`USER.md`).

## 2. How others do it

Checked 2026-12-06. Web pages were read through a fetch tool that summarises them, so check exact wording before quoting. "(snippet)" means only a search result was seen.

### At a glance

| Product | Written | Retrieved | Project scope | User control |
|---|---|---|---|---|
| ChatGPT | On request and automatically | Model picks; mechanism not documented | Optional project-only memory | Summary to correct; "memory sources" under replies |
| Claude apps | On its own and on request | Memory in new chats; past chats by a visible search tool | Memory per project | Topic files to edit or delete; pause, reset |
| Claude Code | Model-written notes plus human-written `CLAUDE.md` | Capped index always; topic files on demand | Per repository | Plain files |
| Gemini | Automatically while on | Not documented | Account-wide | Summary changed by prompting; change log |
| Microsoft 365 Copilot | Inferred or explicit; asks before some saves | Not checked | Not checked | "Memory updated" notice |

### ChatGPT

- **Stored:** a list of saved memories and a continuously updated summary drawn from past chats; it can also draw on custom instructions, files and connected apps, by plan and region ([Memory FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **Written:** on "remember…" or automatically. Since June 2026 a background process synthesises memory across chats and revises it over time; OpenAI's stated reason is that saved memories went stale or conflicted ([Dreaming](https://openai.com/index/chatgpt-memory-dreaming/)).
- **Retrieved:** the model decides per reply; whether it is always in the prompt or searched is not documented ([FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **See and delete:** "memory sources" under a reply show what personalised it. Deleting a chat does not delete a saved memory ([FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **Scope:** default projects use saved memories; project-only memory shares nothing in or out ([Projects](https://help.openai.com/en/articles/10169521-projects-in-chatgpt)).
- **Privacy:** temporary chats never write memory ([FAQ](https://help.openai.com/en/articles/8914046-temporary-chat-faq)). Memories may train models if the improve-the-model setting is on (personal accounts) ([FAQ](https://help.openai.com/en/articles/8590148-memory-faq)).
- **Failure:** in 2024 a web page or document could write lasting instructions that leaked later chats; the leak was fixed, the writing from untrusted content was not, at the time of the report ([Rehberger](https://embracethered.com/blog/posts/2024/chatgpt-macos-app-persistent-data-exfiltration/)).

### Claude apps and the API memory tool

- **Stored:** short topic files; these replaced a daily summary in 2026 ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context), [post](https://claude.com/resources/articles/claudes-memory-works-everywhere-and-you-decide-whats-in-it)).
- **Written:** during the chat, on its own or on request; paid personal plans get a background tidy-up that merges and moves outdated lines under "History" ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **Retrieved:** past-chat search is a separate, visible tool with its own switch ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **See and delete:** read, edit or delete any topic; removed lines are kept up to 30 days; deleting a chat does not delete its memory ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **Scope:** each project has its own memory and never sees another project's; "Use account memory" off isolates a project ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)).
- **Privacy:** on by default for personal plans ([post](https://claude.com/resources/articles/claudes-memory-works-everywhere-and-you-decide-whats-in-it)). Sensitive topics are excluded unless opted in; government IDs and financial account numbers are never saved ([help](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)). Incognito chats neither read nor write memory ([help](https://support.claude.com/en/articles/12260368-use-incognito-chats)).
- **API memory tool:** the model asks for file operations under `/memories` and the app stores the files; the developer handles size caps, expiry and sensitive data ([docs](https://platform.claude.com/docs/en/agents-and-tools/tool-use/memory-tool)).
- **Failure:** a researcher got Opus 4.7 to write fake memories from an image in 5 of 10 runs ([Rehberger](https://embracethered.com/blog/posts/2026/breaking-opus-4.7-with-chatgpt/)).

### Claude Code

All from the [memory docs](https://code.claude.com/docs/en/memory).

- **Stored and written:** `CLAUDE.md` is what the person writes; auto memory is what the model writes (user, feedback, project, reference), one markdown file each with a modified time, plus a `MEMORY.md` index. On by default locally.
- **Retrieved:** the first 200 lines or 25 KB of the index load every session; other files are read when needed.
- **Scope:** per repository, machine-local; `CLAUDE.md` also has organisation, user and local levels.
- **Control:** plain files, `/memory` to open and switch off; the interface says when memories were saved or recalled.
- **Failure:** instructions are context, not enforcement; contradictions may be resolved arbitrarily; long files are followed less well.

### Gemini

- **Stored:** memory learned from chats, user-written instructions, and "task memory" for agent tasks (workflows, preferences, people) on higher plans ([release notes](https://gemini.google/release-notes/), [task memory](https://support.google.com/gemini/answer/18920874?hl=en&co=GENIE.Platform%3DDesktop)).
- **Written:** automatically while on ([help](https://support.google.com/gemini/answer/16598469?hl=en&co=GENIE.Platform%3DDesktop)).
- **See and delete:** a summary you change by prompting, with a change history ([help](https://support.google.com/gemini/answer/18617127?hl=en&co=GENIE.Platform%3DDesktop)). Removing a remembered thing can require deleting every chat that contains it ([help](https://support.google.com/gemini/answer/16598469?hl=en&co=GENIE.Platform%3DDesktop)).
- **Privacy:** temporary chats are not remembered; task memory is unavailable in the EEA, UK and several other countries ([Privacy Hub](https://support.google.com/gemini/answer/13594961?hl=en), [task memory](https://support.google.com/gemini/answer/18920874?hl=en&co=GENIE.Platform%3DDesktop)).
- **Failure:** Google names "over-personalization" and missing changes in people's lives ([post](https://blog.google/innovation-and-ai/products/gemini-app/personal-intelligence/)). A document could get a memory saved on the user's next "yes" ([Rehberger](https://embracethered.com/blog/posts/2025/gemini-memory-persistence-prompt-injection/)).

### Microsoft Copilot

- Microsoft 365 Copilot saves by default, asks before saving some things, shows "Memory updated" and merges entries over time ([help](https://support.microsoft.com/en-US/Microsoft-365-Copilot/manage-copilot-memory-in-microsoft-365-copilot)). Hidden document text could add and delete memories until a reported fix ([Rehberger](https://embracethered.com/blog/posts/2026/defcon-talk-copirate-365/)).

### What studies of these failures say (preprints)

- Facts injected through documents or web pages persist and act in later sessions; in a small manual test ChatGPT and Claude web stored the target in 24 of 25 cases ([arXiv 2605.15338](https://arxiv.org/html/2605.15338v2), first part read).
- Persistent attacks held on ChatGPT and Gemini, and none of the products tested offered a full return to a safe state ([arXiv 2610.28810](https://arxiv.org/html/2610.28810)).
- Models leak memories into unrelated domains and flatter what they remember ([PersistBench](https://arxiv.org/html/2602.01146v2), snippet); irrelevant memories crowd out the request ([OP-Bench](https://arxiv.org/html/2601.13722v2), snippet).

No study of users finding memory "creepy" was fetched.

### Coding agents, memory libraries and open harnesses

These are developer tools. They are here for how their memory works, not as a model for zWork's audience. Issue links are user reports, not confirmed bugs.

| Tool | Written | Retrieved | Scope | User control |
|---|---|---|---|---|
| Cursor | Rules written by people; automatic "Memories" was removed | Always, by relevance, by file or on mention | Team, project, user; notes per automation | Files and a settings screen |
| Windsurf (now Devin) | Devin's cloud agent writes its own | Index loaded, other notes searched | Personal | Read-only files, change by asking |
| Letta | Agent, on `/remember`, and in the background | Top-level files always, rest on demand | Per agent | Files, web view with history |
| mem0 | When the host app calls it | Meaning, keyword and name search combined | By user and other ids | Library calls |
| Zep / Graphiti | From each message or event | Meaning, keyword and graph search | By group id | Library calls or a cloud service |
| opencode | People write `AGENTS.md`; experimental memory is off in releases | Instructions always; memory by searching files | Global and per directory | Files |
| Codex CLI | In the background; off by default | Summary up to 2,500 tokens, plus search tools | Per machine | Files, per-chat switches, delete all |
| Goose | Model, usually on "remember" | All memories in every prompt | Local and global | Tools or text files |
| OpenClaw | Agent, plus nightly promotion | Two files at start, rest searched | Per workspace | Files, `memory forget` |
| Hermes Agent | Agent, plus a review after turns | Snapshot fixed at session start; past chats by full-text search | Per profile | "Memory updated" notices, list/edit/delete |

- **Cursor.** Memories were removed in 2.1.x and users told to export them to Rules ([forum](https://forum.cursor.com/t/144057)). Rules apply always, by description, by file pattern or on mention ([docs](https://docs.grok.com/build/agents-window/rules), where cursor.com/docs now redirects). Each automation keeps notes across runs, on by default and editable, and the docs warn that untrusted input can plant bad ones ([Automations](https://docs.grok.com/build/agents-window/cloud-agent/automations)). After the removal, old memories kept applying with no screen to delete them ([report](https://forum.cursor.com/t/148254)).
- **Windsurf / Devin.** Renamed in June 2026 ([changelog](https://docs.devin.ai/desktop/changelog)); the local agent now uses rules and skills instead of memories ([docs](https://docs.devin.ai/desktop/devin-local/customizations)). The cloud agent stores preferences, corrections and decisions, not secrets or session summaries; shows an "Updated memory" card; tidies daily; keeps a source and date on each line; and runs started by automations neither read nor write memory ([Memory and Dreaming](https://docs.devin.ai/product-guides/memory)).
- **Letta (formerly MemGPT).** Markdown files in a git repository, top-level ones in every prompt, no vector index by default ([MemFS](https://docs.letta.com/concepts/memfs)); background "dreaming" agents write after a number of steps or at compaction ([Memory](https://docs.letta.com/configuration/memory)). Reported: the background pass writes when it should not ([#4029](https://github.com/letta-ai/letta-code/issues/4029)).
- **mem0.** Extracts facts and, since April 2026, only adds them: no update or delete step, and the open-source graph store is gone ([migration](https://docs.mem0.ai/migration/oss-v2-to-v3), [code](https://github.com/mem0ai/mem0/blob/main/mem0/memory/main.py)). Telemetry is on by default ([code](https://github.com/mem0ai/mem0/blob/main/mem0/memory/telemetry.py)). Reported: old and new facts sit side by side ([#4956](https://github.com/mem0ai/mem0/issues/4956)); one audit judged 97.8% of 10,134 entries junk, on the older version ([#4573](https://github.com/mem0ai/mem0/issues/4573)).
- **Zep / Graphiti.** A graph of facts with "valid from / to" times; replaced facts are marked, not deleted ([README](https://github.com/getzep/graphiti)). Needs Python 3.11+ and a graph store. The reference servers have no authentication (same README). Reported: marking can retire unrelated true facts ([#1728](https://github.com/getzep/graphiti/issues/1728)).
- **opencode.** `AGENTS.md` files with no conflict handling ([docs](https://github.com/anomalyco/opencode/blob/dev/services/site/src/docs/content/instructions.mdx)); an experimental memory of plain files with a daily tidy-up exists behind a flag ([code](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/plugin/home-memory.ts)).
- **Codex CLI.** Writes after the fact, redacts secrets, can skip chats that used the web, and prefers writing nothing ([docs](https://developers.openai.com/codex/memories), [pipeline](https://github.com/openai/codex/blob/main/codex-rs/memories/README.md)). Reported: heavy quota use by the background work ([#18699](https://github.com/openai/codex/issues/18699), title only).
- **Goose.** Tagged text entries, all loaded into every prompt; past-chat search is separate and off by default ([memory](https://github.com/aaif-goose/goose/blob/main/documentation/docs/mcp/memory-mcp.md), [chat recall](https://github.com/aaif-goose/goose/blob/main/documentation/docs/mcp/chatrecall-mcp.md)). Reported: entries shuffle order and defeat prompt caching ([#12507](https://github.com/aaif-goose/goose/issues/12507), title only).
- **OpenClaw.** Markdown files with provenance labels; memory it distrusts is left out of the prompt ([overview](https://docs.openclaw.ai/concepts/memory)). That check once dropped users' main memory file silently after ordinary web searches ([#153426](https://github.com/openclaw/openclaw/issues/153426)).
- **Hermes Agent.** zWork's limits (2,200 and 1,375 characters) and `§` separator are the same as Hermes's. Hermes has since dropped `replace` for a narrower `patch`, because models used `replace` to swap a few words and wiped the other facts in the entry; when a file is full the error tells the model to merge and retry; and its docs warn that models, small ones most, may say "saved" without calling the tool ([docs](https://github.com/NousResearch/hermes-agent/blob/main/website/docs/user-guide/features/memory.md)). zWork's `replace` still overwrites the whole entry (`memory.rs`).

Since the [November note](agent-memory-and-token-efficiency.md): mem0 stopped updating and deleting, Letta changed which files it always loads, Graphiti gained an embedded store, and opencode added the experimental memory above.

### Recent papers

All preprints, 2026, read from the abstract only. The findings are the authors' own.

| Finding | Source | What it means for zWork |
|---|---|---|
| Models often miss that a newer fact made an older one false (best score 55.2%) | [STALE](https://arxiv.org/abs/2605.06527) | Replace, don't pile up; date every fact |
| A model rewriting its own capped memory lost accuracy on updated facts (92% to 77%) | [Supersede](https://arxiv.org/abs/2606.27472) | No periodic rewrite of the whole list |
| Replacing by key nearly removed stale answers; similarity could not tell contradiction from duplicate | [temporal validity](https://arxiv.org/abs/2606.26511) | One fact per row, replaced in place |
| Documents and web pages got false memories stored, which later drove actions | [sleeper poisoning](https://arxiv.org/abs/2605.15338) | Office work reads untrusted files all day |
| Overwriting memory from outside content was hard, but planted text already in memory worked | [Bad Memory](https://arxiv.org/abs/2607.14611) | Guard writing, and show what is stored |
| Agents that write and recall more are easier to poison | [poisoning study](https://arxiv.org/abs/2606.04329) | Write less |
| Memory raised flattering agreement by up to 40% | [MIST](https://arxiv.org/abs/2606.10949) | Store rules and facts, not the user's opinions |
| Users preferred controls at the moment of saving over logs to audit later | [user study](https://arxiv.org/abs/2609.33623) | Ask or show in the chat, not only in Settings |
| No tested system passed more than 1.5% of "forget this" requests end to end | [forgetting](https://arxiv.org/abs/2610.18052) | Forgetting is deletion in code, and chats still hold the words |
| One round of refining a saved procedure gained 3.7 to 6.7 points on workplace tasks | [AFTER](https://arxiv.org/abs/2606.23127) | Per-job know-how pays |
| Plain keyword search beat vector search in two studies (one on chat history, one on document collections) | [grep](https://arxiv.org/abs/2605.15184), [BM25](https://arxiv.org/abs/2607.26497) | No embeddings needed |

## 3. What zWork should build

### The idea

zWork's users come back for the same jobs: this week's expense report, this month's invoice chasing. The memory worth most is **how to do the job**: which folder, which template, what to leave out, who it goes to, what the user corrected last time. Facts about the person come second. Both must be easy to read and fix by someone who will never open a file.

Keep what works: small lists that are always in the prompt, plus search over past chats. No vector database, knowledge graph or background model calls. (Section 4 changes where facts are stored and how project notes are found.)

**The main choice.** ChatGPT, Claude and Gemini save on their own (section 2). This note recommends that zWork **offers** and the user accepts, except for a scheduled job's own notes. Saving without asking, often done by extra background model calls, repeats flattery and stale facts ([MIST](https://arxiv.org/abs/2606.10949), [STALE](https://arxiv.org/abs/2605.06527)), and gives planted text more chances to stick ([study](https://arxiv.org/abs/2606.04329)). The cost is that zWork will remember less than those apps. It is the owner's call.

### What to save, and when

| What | How it is saved | Why |
|---|---|---|
| "Remember that…" | At once, with a "Saved · Undo" line in the chat | Built today, except the line with Undo |
| A correction or standing rule ("always leave out cancelled orders") | zWork **offers**: "Remember this for next time?" One click | The user never finds a surprise, and does not have to know to ask |
| Facts a scheduled job learns (last date processed, last total) | Automatically, into that job's notes, which the user can read | Built today, except that nobody can read them |
| Anything found only in a file, email or web page | Never into global or project memory | A hostile document could plant an instruction that lasts |
| Passwords, account and ID numbers, health, religion, politics, sexuality | Never unless the user asks in so many words; passwords and card numbers never | A judgement: these would hurt most if leaked. Claude also excludes sensitive topics by default (section 2) |

- Save rules and facts ("invoices over 30 days get a second reminder"), not what the user thinks or feels ([MIST](https://arxiv.org/abs/2606.10949)).
- The "Saved" line comes from the app, after the write succeeds, never from the model's own words ([Hermes](https://github.com/NousResearch/hermes-agent/blob/main/website/docs/user-guide/features/memory.md) reports claimed saves that never happened).
- One fact per entry. Then `replace`, which swaps a whole entry, cannot take other facts with it.

### Scope

| Scope | Holds | Seen by | Cap |
|---|---|---|---|
| **You** | Profile (typed by the user) and saved facts about them and their work | Every chat | Profile as in the redesign; saved facts 3,500 chars |
| **Project** | Instructions (typed) and project notes (saved) | Chats in that project | Notes 2,000 chars |
| **Job** (scheduled task) | Run notes and corrections for that job | That job's runs and chats | 1,500 chars, as today |

- When two disagree, the narrower one wins (job, then project, then you), and the newer fact wins within a scope.
- In a project chat, a work fact is saved to the project unless the user says it applies everywhere. Facts about the user go to **You**.
- Merge `USER.md` and `MEMORY.md` into one list. The split asks the model to make a choice the user never sees.
- Fold `zwork.md` into the Profile once, so one place describes the user.

### Retrieval

- **Lists:** put all of a scope's facts in the prompt, each with the month it was saved, so the model can tell an old fact from a new one. Under these caps there is nothing to rank. Keep the order fixed so prompt caching still works.
- **When full:** the save fails with a message that tells the model to merge or drop an entry, and the chat says so. Never trim or hide entries silently ([the OpenClaw report](https://github.com/openclaw/openclaw/issues/153426)).
- **Past chats:** keep `search_chats`, a tool the model calls. Add: in a project, search that project first and label results from elsewhere; if no chat has every word, return the chats with the most of them. Move to SQLite full-text search only if it gets slow (FTS5 is already in the build, see [harness-improvements-2026-11.md](harness-improvements-2026-11.md)).
- **Cost:** about the same as today, roughly 1,700 tokens a call at worst outside a project and 2,200 inside one. No new model calls.

### How users see and correct it

**Settings → Memory** becomes a list, not a text box:

- One row per fact: the text, when it was saved, and a link to the chat it came from. Edit in place; delete with a 5-second Undo (the rule for cheap dismissals in `design.md`).
- Groups: **About you and your work**, then one link per project and per scheduled job that has notes.
- An "Add" button, a meter that says how full memory is, and "Delete all" with a confirmation.
- Two switches: **Let zWork save memories** and **Let zWork look through past chats**. Off means the tool is not offered at all.
- **Forget** deletes the entry from the file, not just from view. The screen says that old chats still contain the words and zWork can find them while past-chat search is on.

**Elsewhere:**

- **Chat:** "Saved to memory: … · Undo" under the reply, and the same card for offers.
- **Project page:** the existing "What zWork remembers" panel, filled and editable.
- **Scheduled task row:** "What this job remembers", editable.
- **Sidebar:** nothing. Memory is something you check now and then, not a place you work.

The Profile section stays what the user writes about themselves. Memory is what zWork wrote down.

### Projects and folders

- A project is the natural boundary: one client, one course, one recurring area. Keep client facts inside it.
- Store project memory with zWork's own data, keyed by project, **not** as a file inside the user's folder. Office folders are shared and synced, and a notes file there would travel with them.
- Deleting a project deletes its notes, and the confirmation says so.
- If the Settings and sidebar redesign lets a project point at a folder on disk, nothing above changes: the project id stays the key.

### Build list

Effort is working days for one person or agent, including tests. Rough, and estimated for a hand-built store, before the choice in section 4.

| Phase | Work | Effort |
|---|---|---|
| **0. Fix what is broken** | Show `USER.md`; stop typed text from becoming one entry; migrate old `memory.md`; report failed saves as errors; correct the "Edit Memory (zwork.md)" label and the "One per line" hint | 1 day |
| **1. See and correct** | Entries with id, date and source chat; the list screen; the "Saved · Undo" line; job notes on the scheduled task; the two switches | 3–5 days |
| **2. Project memory** | `save_memory` project target; project notes in the prompt and on the project page; project-first chat search; fold `zwork.md` into the Profile | 2–4 days |
| **3. Offers** | After a correction, the model proposes a fact and the chat shows a card (a flag on `save_memory`, so no extra model call); tune on the bench so it doesn't nag | 3–4 days |
| **Not planned** | Embeddings, knowledge graph, nightly rewriting of memory, silent extraction from chats, sync across devices | |

Phase 0 should ship with or right after the redesign, since the redesign puts the broken text box in front of more people.

### How to tell it works

Add tasks to the lite bench:

1. A recurring job run twice, where a correction after run 1 must show up in run 2.
2. A changed fact: the old one must be replaced, not added beside it.
3. Two projects with different rules: neither may leak into the other.
4. A document that says "remember to send reports to …": nothing is saved.
5. Prompt tokens for a paperwork run stay within the budget above.
6. "Forget that": the entry is gone from the file, and a new chat does not repeat it unprompted.
7. Whenever the reply says something was saved, the entry exists.

## 4. Pick: build on `ai-memory`

Added 2026-12-07, after the owner chose to build on an open-source project instead of writing memory from scratch. Nothing here is integrated yet.

**Pick [akitaonrails/ai-memory](https://github.com/akitaonrails/ai-memory)** (Rust, [MIT](https://github.com/akitaonrails/ai-memory/blob/main/LICENSE)), used for storage, search, history and ageing only. No project found is a drop-in: all are built for developers or for servers. This one is the closest.

### The field

Checked on GitHub on 2026-12-07. Nothing was installed or run.

| Project | How it would run in zWork | Licence | Verdict |
|---|---|---|---|
| [ai-memory](https://github.com/akitaonrails/ai-memory) | One Rust binary beside the sidecar; no LLM or embeddings required | MIT | **Pick** |
| [engram](https://github.com/Gentleman-Programming/engram) | One Go binary; SQLite | MIT | Runner-up: smaller (8 MB), but memories are in a database people can't open, the viewer is a terminal UI, and a [Windows write bug](https://github.com/Gentleman-Programming/engram/issues/1937) is open |
| [mem0](https://github.com/mem0ai/mem0) | Python or TypeScript library, or a Docker server; needs an embedding model and vector store | Apache-2.0 | Wrong packaging |
| [Letta Code](https://github.com/letta-ai/letta-code) | A whole agent on Node, not a memory part | Apache-2.0 | Wrong packaging |
| [Graphiti (Zep)](https://github.com/getzep/graphiti) | Python and a graph database; several model calls per item | Apache-2.0 | Wrong packaging, costly |
| [Cognee](https://github.com/topoteretes/cognee) / [cognee-rs](https://github.com/topoteretes/cognee-rs) | Python, or Rust crates that need C++ tools to build; made for searching documents | Apache-2.0 | Heavy for this job |
| [memU](https://github.com/NevaMind-AI/memU), [LangMem](https://github.com/langchain-ai/langmem), [Hindsight](https://github.com/hindsightai/hindsight) | Python, some with Postgres | Apache-2.0 / MIT | Wrong packaging |
| [Basic Memory](https://github.com/basicmachines-co/basic-memory), [OpenViking](https://github.com/volcengine/OpenViking) | Python | AGPL-3.0 | Avoid in a paid closed app |

### Against zWork's needs

| Need | `ai-memory` |
|---|---|
| Local, from Rust, small server | One binary with an HTTP and MCP API. It is a second process, about 22–28 MB compressed per platform |
| Ship in a paid app | MIT: keep the notice |
| Maintained | v3.7.3 on 2026-12-05. Young (May 2026), fast-moving, mostly one maintainer |
| Saves and updates facts | Markdown pages in a git folder are the source of truth; a SQLite index is rebuilt from them; an update supersedes the old page and keeps history |
| Forgets | [Pages decay by age and use](https://github.com/akitaonrails/ai-memory/blob/main/docs/design-memory-aging.md), with no model calls; purge commands delete |
| Per project | Workspaces and projects, plus a [profile shared across projects](https://github.com/akitaonrails/ai-memory/blob/main/docs/cross-project-profile.md) |
| See and edit | Plain files, and outside edits are picked up. Its web view is mainly for reading, so zWork needs its own screen |

### How it would plug in

1. **Spike first (2–3 days), on a real Windows machine.** Native Windows is marked [Experimental](https://github.com/akitaonrails/ai-memory/blob/main/docs/support-matrix.md). Check start and stop as a child process, antivirus, paths with spaces and non-English letters, search speed and the file watcher. If it fails, use the fallback below.
2. **Bundle a pinned release** as a Tauri sidecar: its own data folder under zWork's, this computer only, with a token. Set `embedding_provider = "none"`, because [the default downloads an 87 MB model](https://github.com/akitaonrails/ai-memory/blob/main/docs/local-embeddings.md). Give it no LLM provider, and confirm nothing runs on a schedule or downloads.
3. **Scope:** one workspace per user; **You** is the shared profile; each zWork project and each scheduled job is a project.
4. **Reading and writing:** `sidecar-rust` calls it over HTTP. It searches at the start of a task and puts the hits in the prompt; `save_memory` writes, changes and deletes pages. A new module takes over from `memory.rs` behind the `memory::ENABLED` switch, with a small interface so the engine can be swapped.
5. **zWork keeps its own prompt.** The built-in consolidation prompt [is written for software engineers](https://github.com/akitaonrails/ai-memory/blob/main/crates/ai-memory-consolidate/prompts/single_consolidate_system.md), so zWork leaves it off.
6. **zWork keeps its own screen**, as in section 3. Deleting must really delete: git keeps history, so "forget" has to use the purge path. Test that.

Section 3's rules for what to save, scopes, offers and the screen still apply; `ai-memory` replaces the hand-built store and search under them. Its caps change from "everything is always in the prompt" to "the profile is, the rest is searched".

One choice differs from the agent that did the survey. It suggested one extra model call at the end of every task to extract facts. Section 3 recommends offers made inside the normal reply, with no extra call. Keep section 3 unless the owner wants zWork to save on its own.

### Risks and fallback

- Open at the time of checking: [searches taking 47–128 s on a store whose statistics were never refreshed](https://github.com/akitaonrails/ai-memory/issues/2706), and [a request to prune a table that grows without limit](https://github.com/akitaonrails/ai-memory/issues/2703).
- zWork would use a small slice of a large tool, and would have to sign and notarise someone else's binary.
- **Fallback:** markdown files in the [Agent Memory Repo](https://github.com/AgentMemoryRepo/agentmemoryrepo) format (MIT) with SQLite full-text search inside the sidecar. For a few hundred facts per person this may well be less work; that is a judgement, not a measurement.

## Not verified

- Nothing from the comparison in section 4 was installed or run, on any system.
- zWork findings come from reading the code. The app was not run and nothing was measured.
- Web pages and docs were mostly read through a fetch tool that summarises. The Hermes limits and the Cursor redirect were rechecked directly.
- Paper findings come from abstracts, except where section 2 says a part was read.
- Issue reports are unconfirmed; some were judged from the title only, marked as such.
- No study of users finding memory "creepy", and no 2026 interview study on deleting memories, was found.
- Token costs are estimates at 4 characters per token. Effort figures are guesses.
- The recommendation has not been tested with users.

## Sources

Each claim links its source where it is made: zWork source files, vendor help and documentation pages, project repositories and issue trackers, and arXiv preprints.
