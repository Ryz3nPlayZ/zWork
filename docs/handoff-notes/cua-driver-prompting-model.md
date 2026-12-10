---
name: cua-driver-prompting-model
description: "How cua-driver output is meant to be interpreted by an agent — the canonical AX-vs-pixel decision tree, plus how Hermes/Anthropic structure computer-use prompting"
metadata: 
  node_type: memory
  type: reference
---

zWork drives the macOS desktop via cua-driver's **MCP / AX-tree path** (`capture_mode:"ax"`, `[element_index N]` tags). The canonical doc for interpreting that path's output is `libs/cua-driver/docs/tool-output-format.md` in [trycua/cua](https://github.com/trycua/cua/blob/main/libs/cua-driver/docs/tool-output-format.md). Key guidance encoded there (use when writing the `computer-use` SKILL.md):

- **`screenshot`** output enumerates on-screen windows with `pid` + `window_id` — that's the discovery step (zWork does the equivalent via `list_windows`).
- **`get_window_state`** returns the AX tree with `[index]` tags + a turn counter + a screenshot.
- **The AX-vs-pixel heuristic (most important):** `get_window_state` warns when the AX tree is small (~tens of elements) → the app uses custom rendering (Blender, Electron, games) → **fall back to pixel clicks** `click(pid, x, y)` using coordinates from the screenshot. zWork's `desktop_capture` returns `element_count` implicitly (size of tree); a good skill teaches the agent to detect a thin tree and switch to coordinates.
- **`zoom`** for precision → re-click with `click(pid, x, y, from_zoom=true)` where coords are in the zoomed image.
- Every driver tool returns "✅ + concise summary" (no structured JSON to the model) — designed for fast parsing.

**Hermes (NousResearch/hermes-agent)** does NOT do computer-use itself — it delegates desktop to a separate MCP server **`computer-use-linux`** (AT-SPI accessibility tree = Linux's analog of macOS AX). This validates zWork's architecture: a11y-tree → element id → act, vision as fallback. Hermes' notable pattern for zWork's skills system: skills are **self-improving** (created from experience, refined during use, auto-injected into the system prompt) — the `agentskills.io` open standard. zWork's `skills.rs` auto-injects via `format_for_system_prompt()` already; the growable/mutable quality is the missing piece.

**Anthropic computer-use best practices** (apply to any vision fallback): keep screenshots at XGA/WXGA (≤1280×800) to avoid coordinate drift; treat screenshots/page DOM as **untrusted** (prompt injection); add loop guardrails (max-steps, idempotent actions, completion checks). See [[cua-driver-dependency-model]] and [[zwork-iron-workflow]].
