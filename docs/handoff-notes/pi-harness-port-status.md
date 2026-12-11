---
name: pi-harness-port-status
description: "State of the pi (pi-coding-agent) Rust port in sidecar-rust/src/harness + the agent/harness_turn.rs bridge; legacy loop is deleted; how to smoke-test"
metadata:
  type: project
---

As of 2026-09-21 (branch `harness/pi-port`, commit 94f53df): the pi port is the
ONLY agent loop. `sidecar-rust/src/harness/*` = agent loop, providers,
compaction, core tools; `src/agent/harness_turn.rs` = bridge that keeps zWork's
wire events / chatstore / gates / traces identical. The legacy loop
(`run_agent_turn_legacy`, `agent/llm/`, `agent/compaction.rs`, `ZWORK_HARNESS`
switch) was deleted at parity. `agent/mod.rs` now only holds shared helpers
(error classification, gates/questions/approved-commands registries, RunGuard,
DoomLoopDetector); `agent/trace.rs` = JSONL trace; `agent/prompts.rs` =
`build_user_content` only. Sub-agents (`spawn_agent`) also run on the harness.

Under the harness the model gets pi tools `read/bash/edit/write/grep/find/ls`
(native, no rg/fd binaries — user rejected bundling extra binaries); legacy
`run_command/read_file/write_file/replace_file_content/grep_search/list_dir`
are filtered out and the system prompt is rewritten (`rewrite_prompt_for_pi_tools`).

**How to smoke-test without touching ~/.zwork:** set `ZWORK_HOME` to a scratch
dir containing a settings.json with a custom model (shape anthropic, credential
"anthropic", model_id "deepseek-flash", base_url_override from
~/.claude/settings.json env ANTHROPIC_BASE_URL, api_keys.anthropic = the
ANTHROPIC_AUTH_TOKEN there); run `target/debug/rwork-backend` with
`ZWORK_PORT=18877 ZWORK_SIDECAR_TOKEN=x`; POST `/api/chat/stream` with header
`x-zwork-token`. `__claude_code__` model fails (reads `model: opus[1m]` from
~/.claude/settings.json, DeepSeek rejects it) — pre-existing.

**Why:** user wants pi's simplicity/capability as the harness, with zWork's
own plumbing (Composio/MCP/desktop/browser tools, gates, SKILL.md skills).
**How to apply:** new agent features go in `harness/` or `harness_turn.rs`.
Next candidates: pi's bundled SKILL.md skills (docx/pptx/xlsx/pdf — check
license), usage tracking (see [[zwork-harness-vs-opencode]]).
Related: [[zwork-harness-vs-opencode]], [[agent-phantom-tool-loop-bug]].
