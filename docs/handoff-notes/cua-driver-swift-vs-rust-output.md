---
name: cua-driver-swift-vs-rust-output
description: "macOS Swift CuaDriver.app and cua-driver-rs (Windows/Linux) differ in tree tags, screenshot delivery and launch_app routing — sidecar must handle both"
metadata:
  node_type: memory
  type: project
  modified: 2026-10-21T21:34:59.360Z
---

macOS runs the Swift CuaDriver.app; Windows/Linux run the bundled cua-driver-rs. Their outputs differ, and code written against the Swift one silently broke Windows (found 2026-10-21 via the Windows CI real-driver test):

- Tree element tags: Swift `[element_index N]`, Rust `- [N] role`. `is_element_line` in sidecar `cua/mod.rs` accepts both.
- Screenshots: Rust ignores `screenshot_out_file` and returns the PNG only as an inline MCP image block; `McpClient::call` copies it into `screenshot_png_base64`.
- Windows `launch_app {name}` can fail with "Failed to activate packaged app" for desktop apps (AppsFolder path IDs); fall back to `{path}`.

**Why:** cfg!(macos)-only testing hid all three; each made Windows computer use fail outright.
**How to apply:** when touching driver output parsing, check the cua-driver-rs source at the bundled tag (gh api repos/trycua/cua/contents/libs/cua-driver/rust/crates/platform-windows/...) and keep the Windows CI "Desktop control against the real driver" step green. See [[cua-driver-dependency-model]], [[ci-runs-on-main-only]].
