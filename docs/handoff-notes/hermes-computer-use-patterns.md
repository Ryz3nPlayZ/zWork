---
name: hermes-computer-use-patterns
description: "Patterns from Hermes Agent's computer_use tool (cua-driver backend) worth adopting or consciously skipping in zWork"
metadata: 
  node_type: memory
  type: reference
---

Hermes (NousResearch/hermes-agent) drives macOS desktop via the **same cua-driver** zWork uses, over the **same MCP-over-stdio** transport. Its `computer_use` tool architecture (traced from source by the user, 2026-06-15) yields three concrete patterns worth adopting in zWork, and several that don't apply (Hermes is Python + sync→async bridge + a single consolidated `action`-enum tool; zWork is Rust + natively async + separate per-action tools):

**Worth adopting (real gaps in zWork):**
1. **Capture element cap.** Hermes caps a capture at 100 elements (hard max 1000) and reports `truncated_elements`. zWork's `desktop_capture` returns the *entire* `tree_markdown` with NO cap → a dense app (Slack, VS Code, an Electron app, a big Safari page) can dump thousands of `[element_index]` lines into the agent's context and blow it. Highest-value fix.
2. **Exactly-once auto-reconnect.** Hermes detects `ClosedResourceError`/`BrokenPipeError` on the MCP transport and reconnects once (no infinite loop) if cua-driver restarts. zWork's global `OnceCell<Arc<McpClient>>` (cua/mod.rs) means a single driver crash/restart = desktop control dead until full app restart. Robustness gap.
3. **Hard-blocked catastrophic key combos** (always denied, independent of approval mode): `cmd+shift+backspace` (empty Trash), `cmd+option+backspace` (force-delete), `cmd+ctrl+q` (lock screen), `cmd+shift+q` (log out), `cmd+option+shift+q` (force log out). Plus regex-blocked type patterns (`curl … | bash`, `sudo rm -rf`, fork bomb). This is *accident prevention*, not auth — squarely within "make it work without nuking the user's machine."

**Consciously NOT adopting (solves problems zWork doesn't have):**
- Consolidated single-tool schema (`computer_use(action=...)` enum): Hermes does this to compress the tool list; zWork's separate `desktop_*` tools work fine and consolidating is a big refactor for marginal token savings. Skip.
- Backend ABC + `_NoopBackend`: YAGNI until a second backend exists. Skip.
- asyncio-on-daemon-thread bridge: Hermes is Python (sync tool dispatch, async MCP SDK); zWork is Rust (natively async) — the problem doesn't exist. Skip.
- SOM (Set-of-Mark) vision mode: Hermes draws numbered overlays on screenshots for vision models. zWork is deliberately AX-only for Phase 1 (see [[zwork-iron-workflow]]); the thin-tree guidance added to the system prompt is the manual fallback. When zWork adds vision, SOM-over-screenshot is the proven pattern — already on the deferred list.

**Nice-to-have ergonomics (defer):** `capture_after=True` param on any action → auto follow-up capture in one tool call, saving a round-trip. Low priority.

See [[cua-driver-prompting-model]] and [[cua-driver-dependency-model]].
