---
name: cuadriver-cursor-overlay-energy-bug
description: CuaDriver 0.5.5 daemon burns ~45% CPU via an unstoppable cursor-overlay render loop; the durable fix is zWork tearing the daemon down when idle
metadata: 
  node_type: memory
  type: reference
---

The CuaDriver.app daemon (`/Applications/CuaDriver.app/Contents/MacOS/cua-driver serve`, identity `com.trycua.driver`) burns **~43–46% CPU continuously** via its **agent-cursor overlay**: a transparent CoreAnimation CALayer that commits `CA::Transaction::flush_as_runloop_observer` on every display refresh (vsync). Sample stack: `cua_driver::main → platform_macos::cursor::overlay::run_on_main_thread → CA::Transaction::flush`. The `cua-serve` tokio thread itself sleeps correctly (`Condvar::wait`); the main-thread render loop is the hog.

Per the driver's own docs the cursor is "shown only for a DECLARED session" and "removed by end_session or the idle-TTL" (`idle_hide_ms` default 20000). **In practice none of that stops the render loop** — the daemon sat at 43% for 23+ min with zero sessions and zWork idle. zWork does NOT declare sessions (AX-only, `element_index` clicks), so it has no need for the overlay at all.

**Cannot be disabled in 0.5.5 (all three tried, 2026-06-17):**
- `cua-driver config set agent_cursor.enabled false` → prints "Config updated" but value stays `true`. Silent no-op.
- Hand-written `~/.cua-driver/config.json` with `agent_cursor.enabled:false` → **ignored** by the daemon (`config show` still `true`).
- `config set` only mutates a *running* daemon's memory and writes no file; `diagnose` shows user-data dir `~/.cua-driver` has no config.json by default.

**Immediate relief:** `cua-driver stop` → 0% CPU. zWork's MCP proxy relaunches the daemon on demand (default behavior; it does NOT pass `--no-daemon-relaunch`/`CUA_DRIVER_RS_MCP_NO_RELAUNCH`), so stopping is seamless.

**FIXED UPSTREAM in cua-driver-rs v0.5.6 (2026-06-18):** PR #1865 "stop idle overlay frame ticks" stops the vsync render loop when no session is active — i.e. the **root cause of the ~45% burn is fixed**. v0.5.7 (same day) also fixes `set_config {key,value}` persistence (the `agent_cursor.enabled` no-op) and the Windows idle-overlay CPU + orphan-mcp-child issue. So once the daemon is ≥0.5.6 this bug is gone without any zWork-side workaround.

**Resolution (shipped in alpha.15, 2026-06-18):** the driver lifecycle is now MODEL-DRIVEN, not timer-driven. The agent calls `desktop_start_session` before its first `desktop_capture` and `desktop_end_session` after ALL desktop work (the system prompt in `settings.rs` enforces this). The `idle_teardown_task` survives only as an idle *backstop* — `ZWORK_IDLE_TEARDOWN_SECS` (default **1800s**, 0 = disabled) — because with the bug fixed in ≥0.5.6 the old 180s timer would cause mid-task reconnect churn (~1–2s reconnect per wake) for ~0% CPU saved. The quit-time `stop_cua_driver_on_quit` stays (clean exit). CI's bundled stdio **proxy** is now 0.5.7; the installed **daemon** is the user's to update — and bundling the whole `CuaDriver.app` + auto-install to `~/Applications` (see [[cua-driver-dependency-model]]) removes the manual step entirely.

**Durable fix (IMPLEMENTED 2026-06-18, shipped in the alpha.15 bundle):** zWork now tears the daemon down when desktop control is idle, so the ~45% only applies during active control windows. (Kept as a fallback for pre-0.5.6 daemons per the upstream-fix note above.)
- Backend `cua::idle_teardown_task` (spawned in `sidecar-rust/src/main.rs`) checks every 30s; after `IDLE_TEARDOWN_SECS` (180s) with no desktop *control* op, it calls `cua::teardown_driver()`, which (a) drops the cached `McpClient` (→ `kill_on_drop` kills our `cua-driver mcp` proxy) and (b) runs `cua-driver stop` (kills the persistent daemon). The `CUA` static was changed from `OnceCell` to `Mutex<Option<Arc<McpClient>>>` so it reconnects on the next `client()` call.
- Idle is tracked by `mark_desktop_use()`, called from capture/click/type/key/scroll/set_value/launch_app only (NOT list_apps/check_permissions — read queries shouldn't keep the daemon warm).
- On app quit, `stop_cua_driver_on_quit()` (Tauri `app/src-tauri/src/main.rs`, macOS-only) runs `cua-driver stop` so the daemon doesn't outlive zWork.
- The daemon's TCC grants survive restart (see [[cua-driver-dependency-model]]), so start/stop is free.

**Upstream bugs to report to trycua/cua:** (1) overlay render loop spins from startup with no session; (2) `config set agent_cursor.enabled` is a no-op in 0.5.5; (3) daemon ignores `~/.cua-driver/config.json`; (4) `idle_hide_ms` doesn't stop the render loop. Note: zWork bundles cua-driver **0.5.3** for its stdio proxy but the installed daemon is **0.5.5** — version skew to align (won't fix this).
