# New agent repos (Dec 2026) and what zWork should take from them

Date: 2026-12-17. Method: I read the source and docs of each repo at its default branch on Dec 17, and the MiniMax Code technical report. Then I compared the findings with zWork at `88f265b` (`main`). Nothing downloaded was run, built or installed. Numbers that come only from the project's own authors are marked **self-reported**.

Earlier notes in this folder already reviewed Hindsight and context-mode ([agent-memory-and-token-efficiency.md](agent-memory-and-token-efficiency.md)) and listed most add-on ideas ([harness-improvements-2026-11.md](harness-improvements-2026-11.md), tracked in THE-155). This note adds what is new since then and does not repeat them.

## What to do first

| # | Change | Issue | Effort | Why |
|---|---|---|---|---|
| 1 | Keep the tool list fixed when `find_tools` or `use_app` switch tools on | THE-257 | 1–2 days | Each switch-on changes the tools sent to the model, which sit at the top of the cached prompt, so the next request misses the whole cache. New finding. |
| 2 | Write memory notes on a cheap model | THE-258 | ~1 day | `memory/capture.rs` makes one extra call per turn on the chat's own model, Opus included. |
| 3 | Make big tool and connector output searchable | THE-155 item 3 | 2–3 days | Still unbuilt. Biggest saving on business jobs with large CRM, mail and sheet results. |
| 4 | Trivy in CI, every GitHub Action pinned to a commit hash, SBOM on release | THE-259 | ½–1 day | Workflows use tags today, and nothing scans dependencies. Buyers ask about both. |
| 5 | Business skills (to-questionnaire, handoff, grilling) and a weekly market-watch job | THE-260, THE-261 | ~1 day | Sellable features with almost no code. |

After these: the script tool (THE-155 item 9), with a benchmark first (see MiniMax Code below).

## MiniMax Code

[Repo](https://github.com/MiniMax-AI/minimax-code), MIT, v0.8.5. A coding and office agent CLI built on Pi (it bundles pi-mono). Report: [arXiv 2612.13801](https://arxiv.org/abs/2612.13801).

**The "−57% tokens vs Claude Code" chart.** It is Table 15 of the report: MiniMax's own M4 model run through 8 harnesses, 230 tasks, one run each, every harness on its defaults.

| Harness | Score | Tokens per task | Weighted cost per task |
|---|---|---|---|
| Claude Code | 58.18 | 48.2M | 11.16 |
| MiniMax Code | 57.59 | 20.7M | 5.01 |
| Codex | 56.90 | 21.3M | 5.03 |
| OpenCode | 56.96 | 25.7M | 6.04 |
| Pi | 54.19 | 17.4M | 4.21 |

- Claude Code was run on MiniMax's model, not Claude. **Self-reported.**
- Score gaps are inside the noise (vs Claude Code: −0.59 pt, 95% interval −3.65 to +2.46).
- Against Codex the cost gap is 0.4%. Most of the gap to Claude Code is its defaults.
- Cache reads were 94.5% to 97.7% of all tokens. Cache hits decide the bill.

**Mechanisms worth knowing.**

- **Prefix freeze:** the tool list and skills catalog stay fixed for each compaction window. Tools found by `tool_search` come back as a tool result and are called through one `mcp_invoke` tool; removed tools answer "unavailable". Reported: 95.9% fewer uncached tokens. zWork gap: `find_tools` and `use_app` call `lane.set_active_tools` (`sidecar-rust/src/agent/harness_turn.rs` ~L704, ~L784), and the request's tools come from that list (`harness/runtime/drive/generation.rs` ~L173). → THE-257.
- **Tool search:** defers MCP tools past 64 tools or ~15% of the window. zWork already has this (`connectors/mcp/search.rs`).
- **run_code:** a QuickJS sandbox where the model scripts tool calls. 23% fewer tokens on coding, 44% fewer on office tasks (GDPval), but office score −1.7 pt. A trade-off, not a free win.
- **Coordinator with cheap workers:** 55% to 77% lower API cost on 111 tasks. **Self-reported.**

**Skip:** the harness itself, its SDKs and ACP.

## context-mode

[Repo](https://github.com/mksglu/context-mode), **Elastic License 2.0** (no hosted service; zWork has a cloud, so copy the idea, not the code). An MCP server and hooks: big reads (>16 KB), curl and web fetches run in a sandbox, output goes to SQLite FTS5 (4 KB chunks, BM25 + trigram), the model gets a summary and searches; after compaction a ≤2 KB state block is restored. 99.4% median output-byte saving, **self-reported**, bytes only.

zWork already spills big output to a file (`harness/tools/truncate.rs` `truncate_or_spill`). Still missing at `88f265b`: the index, a `search_output` tool, and Composio results going the same way. → THE-155 item 3.

## Hindsight

[Repo](https://github.com/hindsightai/hindsight), MIT. Python server with Postgres. Retain, recall (meaning, keywords, graph, time, re-ranked) and reflect; observations with evidence counts; "pages" that keep standing answers current; secret and PII redaction. New since the November note: small **decision models** (a 0.8B "worth remembering?" model, a 114M re-ranker, a 112M embedder) that replace big-model calls.

Ideas to take: run the memory observer on a cheap model or skip turns with nothing to keep (→ THE-258); "pages" for business facts that must stay current (refund policy, account owner); evidence on every inference. Don't embed the server. If zWork sells to teams, its MCP endpoint per memory bank could be supported as a connector.

## mattpocock/skills

[Repo](https://github.com/mattpocock/skills), MIT. Plain SKILL.md files. Non-coding skills that fit office work: `to-questionnaire`, `handoff`, `grilling` (→ THE-260). The in-progress `ea` skill (dated history wiki, retro every ~5 sessions) is close to our lessons file (THE-141); reread when it stabilises.

## last30days-skill

[Repo](https://github.com/mvanhorn/last30days-skill), MIT, v4. Python engine, Rust core (dedupe, clustering, relevance), Go MCP server as `.mcpb`. Free sources: Reddit, HN, GitHub, Polymarket. Others need keys or a paid scraper. It can read browser cookies for X and logged-in Reddit; its own docs say the latter may break Reddit's terms. For zWork: a weekly market-watch template on free sources only (→ THE-261).

## Trivy

[Repo](https://github.com/aquasecurity/trivy), Apache-2.0. Scanner for known vulnerabilities, misconfigurations, secrets and SBOMs. Trivy itself was compromised in March 2026: trivy v0.69.4 and 76 of 77 `trivy-action` tags served an infostealer ([GHSA-69fq-xp46-6x23](https://github.com/aquasecurity/trivy/security/advisories/GHSA-69fq-xp46-6x23)). Use v0.69.3+ / `trivy-action` v0.35.0+, pinned by hash. zWork's workflows pin every action by tag today. → THE-259. Apply the same rule to skill and plugin installs (THE-155 item 4).

## claude-code-best-practice

[Repo](https://github.com/shanraisshan/claude-code-best-practice), MIT, docs only. A reading list for harness work. Its advanced tool use report quotes BrowseComp gains from filtering search results in code (secondhand). Nothing to install.

## Decepticon

[Repo](https://github.com/BitterSecurity/Decepticon), Apache-2.0. An autonomous red-team agent. Different market and a liability for an office assistant: skip. Two neutral design ideas: model profiles per role (economy / best / test) instead of effort levels, and opt-in telemetry with a `preview` command that prints exactly what would be sent.

## openai/plugins and HyperFrames

- [openai/plugins](https://github.com/openai/plugins): Codex example plugins (SKILL.md + MCP in one install). **No licence**, so read, don't copy. Confirms the plugin shape is shared across vendors.
- [HyperFrames](https://github.com/heygen-com/hyperframes): Apache-2.0, HTML to MP4 with agent skills. An opt-in store skill for marketing users; needs a headless browser and video tools, so not in the default bundle.

## Skip list

- MiniMax Code as a harness, its SDKs and ACP.
- context-mode's code (licence).
- Hindsight's server inside zWork (Python + Postgres in a desktop app).
- Decepticon.
- last30days' cookie and paid-scraper sources by default.
- Trivy, or any action, by mutable tag.
- Copying code from openai/plugins (no licence).
- MiniMax's chart as proof that zWork is wasteful: it's their model, and the gap to Codex is under 1%.
