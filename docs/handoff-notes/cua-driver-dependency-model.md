---
name: cua-driver-dependency-model
description: "cua-driver dependency: bare Mach-O can't be bundled (signature-killed), but the WHOLE CuaDriver.app can be — zWork auto-installs it to ~/Applications on first run; TCC grants live on the daemon (com.trycua.driver)"
metadata: 
  node_type: memory
  type: project
---

zWork's desktop control depends on **CuaDriver.app** — signed/notarized `com.trycua.driver`, TeamID YCK386LBJ7. The bare `cua-driver` Mach-O **cannot** be bundled, but the **whole `.app` can be**, and as of 2026-06-18 zWork bundles it and self-installs it on first run (see below).

**Why the bare binary fails (discovered 2026-06-14 after hours of debugging):** `cua-driver mcp` is a thin **proxy** that `open -n -g -a CuaDriver`-launches the CuaDriver.app **daemon**, and the daemon is the process that actually holds the Accessibility/Screen-Recording TCC grants (source.attribution = "driver-daemon"). A copy of the bare `cua-driver` Mach-O ripped out of its `.app` bundle is unusable — macOS kills it at exec (`spctl`: "signature modified") because the embedded signature only validates as part of the CuaDriver.app bundle. The bundled proxy binary and the installed daemon binary are byte-identical (same SHA), but only the in-bundle one passes Gatekeeper. So `sidecar-rust/src/cua/mcp_client.rs::find_cua_binary` checks `/Applications/CuaDriver.app` first (for the proxy).

**The whole-app fix (implemented 2026-06-18):** the bare-binary limitation does NOT apply to the whole `.app` bundle. Bundling the **entire** `CuaDriver.app` (not a ripped Mach-O) preserves its signature, so it stays launchable and TCC grants still attach to `com.trycua.driver`. zWork now:
- bundles `CuaDriver.app` as a Tauri resource (glob `CuaDriver.app/**/*` in tauri.conf.json; staged by `scripts/prepare-bundle.cjs`, which `ditto`s it from `/Applications/CuaDriver.app` on a macOS build machine — must use `ditto`, not node `fs` copy, because node copy drops the executable bit).
- on startup, `ensure_cuadriver_installed` (app/src-tauri/src/main.rs, macOS-only) copies the bundled `.app` to `~/Applications/CuaDriver.app` via `ditto` IF it's not already in `/Applications` or `~/Applications` (never overwrites a newer existing install — version skew is parked), then `lsregister -f`s it so the proxy's `open -a CuaDriver` resolves immediately.
- `~/Applications` is used (not `/Applications`) because it's user-writable without admin and is a LaunchServices-indexed location.

**STATUS: VALIDATED on-device 2026-06-19 (alpha.15→16).** Built a local aarch64 dmg with the real 0.5.7 CuaDriver.app bundled (signature valid inside `zWork.app/Contents/Resources/CuaDriver.app`, exec bit preserved); first launch `ensure_cuadriver_installed` auto-installed it to `~/Applications/CuaDriver.app`; `/api/desktop/status` returned `driver_ok:true, accessibility:true` (grant attaches to com.trycua.driver). Screen Recording stayed false and is now surfaced as OPTIONAL in the UI (capture is AX-only).

**⚠️ CI RELEASE BLOCKER (found 2026-06-19):** `.github/workflows/release.yml`'s `macos-universal` job downloads ONLY the bare proxy (`cua-driver-rs-0.5.7-darwin-universal-binary.tar.gz` → `binaries/cua-driver`) and does NOT fetch the `CuaDriver.app` bundle. The CI runner has no `/Applications/CuaDriver.app`, so `prepare-bundle.cjs` (run via `beforeBuildCommand`) stages a **placeholder** → the published `.dmg`'s `Resources/CuaDriver.app` is empty → `ensure_cuadriver_installed` falls back to manual install → **the auto-install headline feature is silently broken in every CI-built release.** Local builds work only because the dev machine has `/Applications/CuaDriver.app` (or `ZWORK_CUADRIVER_APP` set — verified working 2026-06-19: built `zWork_0.5.0-alpha.15_aarch64.dmg` with a real 0.5.7 app, inner sig valid, exec bit preserved). FIX (not yet applied): in the `macos-universal` job, also download `cua-driver-rs-0.5.7-darwin-universal.tar.gz` (the NON-`-binary` variant — it contains `CuaDriver.app/`), extract it, and export `ZWORK_CUADRIVER_APP` pointing at the extracted app before the `Build universal macOS app` step; `prepare-bundle.cjs` already honors that env var. Do NOT tag a public release until this is fixed.

**How to apply:**
- Shipping model = zWork (curl-install, no signing) **bundles** CuaDriver.app and self-installs it. A manual install is only the fallback if the bundled copy is a placeholder (prepare-bundle.cjs couldn't find `/Applications/CuaDriver.app` at build time → `.placeholder` only → ensure_cuadriver_installed sees no `Contents/Info.plist` and logs "install manually").
- TCC grants go to **CuaDriver**, never to zWork. The `/api/desktop/status` + `/api/desktop/permissions/grant` sidecar endpoints read/grant the *daemon's* identity via the MCP `check_permissions` tool — NOT zWork's own identity. zWork needs no Accessibility grant itself.
- If `driver_ok:false`, check whether CuaDriver.app is installed and the daemon is reachable before suspecting permissions.
- The driver speaks standard MCP: tools are invoked via `tools/call {name, arguments}`, results come back in `result.structuredContent` (e.g. `get_window_state` → `{tree_markdown, window_id, pid, element_count}`; `check_permissions` → `{accessibility, screen_recording, source}`). Bare method names return "Unknown method".
- `get_window_state` requires both `pid` AND `window_id`; resolve window_id via `list_windows({pid, on_screen_only:true})` first. See [[zwork-iron-workflow]].
- For the energy-bug teardown + idle daemon lifecycle, see [[cuadriver-cursor-overlay-energy-bug]].
