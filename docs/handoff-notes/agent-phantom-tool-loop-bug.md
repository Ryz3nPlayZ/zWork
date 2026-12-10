---
name: agent-phantom-tool-loop-bug
description: parse_text_tool_calls scraped tool names from model prose → infinite loop → quota 429; fallback now DELETED; native unified-LLM loop restored (goose subprocess reverted)
metadata: 
  node_type: memory
  type: project
---

The agent loop (`sidecar-rust/src/agent/mod.rs`) once had a catastrophic footgun: `parse_text_tool_calls` ran whenever a turn produced text but no structured tool call, scraping tool names out of the model's English narration. DeepSeek v4 Pro narrating "I'll grab a browser_snapshot first" got parsed into a real `browser_snapshot` call every turn — one run executed it **190× in a row** (all id `text_tc_0`, empty input) until the quota 429'd. The "model repeating the same text" symptom was all 190 turns' prose concatenated into the single assistant message.

**Resolution (commit a773006):** the entire prose-scraping fallback is now **DELETED** — `parse_text_tool_calls`, `KNOWN_TOOLS`, `extract_balanced_parens`, `parse_tool_args`, the `ZWORK_TEXT_TOOL_FALLBACK` branch, and its regression test are all gone. Tool calls enter the system *only* as structured `LlmEvent::ToolCall` events assembled complete by `agent/llm/tool_stream.rs` (index-keyed accumulator, loud errors on malformed JSON). That makes the phantom-loop class structurally impossible — there is no code path that invents a tool name from prose. This also reverted the goose-subprocess detour (see [[zwork-harness-vs-opencode]]).

**How to apply:**
- Do NOT reintroduce any text→tool-call parsing on the hot path. Models lacking native tool support simply won't call tools (acceptable; goose's `toolshim` is the opt-in pattern if ever needed).
- Runaway guards kept: `DoomLoopDetector` (3 identical consecutive calls → halt) + hard turn cap (default 80, `ZWORK_MAX_TURNS` overrides, `0` = unbounded, emits a UI error when hit). `repair_history_alternation` also kept.
- The unified streaming layer `agent/llm/` (`stream_llm` → `LlmEvent`) is the active provider seam; per-turn trace at `~/Library/Application Support/zWork/state/logs/agent.jsonl` — kinds: `request`, `tool_call`, `tool_dispatch`, `tool_result`, `error`, `finish`, `compaction_error`.
- Frontend contract: ONE assistant message per user turn; `delta` events append to it (store.ts:1668). Don't restructure without changing both sides.
- Compaction: `compaction::compact_conversation_history` is wired in (no-op below ~200k tokens / 800k chars). Summarization runs on the CHEAP tier of the same provider via `compaction::compaction_model_id` (commit c291755): deepseek-v4-flash / claude-haiku-4-5 / gemini-2.5-flash / gpt-4.1-mini, with `ZWORK_COMPACTION_MODEL` to pin an exact id. Never burns the model driving the chat.

Related: [[zwork-harness-vs-opencode]] (the unified LLM layer this loop sits on — now active, not just a plan).
