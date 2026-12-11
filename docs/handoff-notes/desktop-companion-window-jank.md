---
name: desktop-companion-window-jank
description: "Why every desktop companion/overlay attempt looked janky (plain Tauri window), and what a real one needs (non-activating NSPanel)"
metadata:
  node_type: memory
  type: project
  modified: 2026-12-08T00:07:06.540Z
---

The desktop companion (a pet-style buddy that floats above every window) is hidden on main (`COMPANION_ENABLED = false` in app/src-tauri/src/main.rs). The user has stopped attempts more than once: each one turned out "some sort of a shitty overlay that acts as like somewhat as a registered apps separate window, but also not". The problems were visible or invisible borders, a background, clicking it opening a whole window, cut-off text, and not being able to type into it (2026-11-21, restated 2026-12-07).

Root cause: the "overlay" window in tauri.conf.json is an ordinary Tauri NSWindow with transparent, alwaysOnTop and no decorations. A window like that activates the app when clicked, still catches clicks on its empty transparent parts, and is a fixed 136×124 size, so the chat bubble gets clipped or the window has to be resized.

**Why:** the user won't accept another overlay that's half a window. The next attempt has to look native from the start.

**How to apply:**
- Prototype in a branch and show it before it goes anywhere near main.
- Build it as a non-activating NSPanel (for example the tauri-nspanel crate) that:
  - can become key without activating the app, so typing works;
  - sits at a high window level;
  - joins all Spaces and shows over full-screen apps;
  - lets clicks pass through everywhere except the sprite;
  - has a webview with no background;
  - is one fixed canvas big enough for the chat bubble, so it never resizes.
- If a webview still can't be made fully clear, draw it natively.

Related: [[cua-driver-dependency-model]]. The user named "duet" as a reference for this style.
