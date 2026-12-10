---
name: permission-poll-launches-cuadriver
description: "zWork's Settings permission poll called check_permissions(false) → client() → launched+kept the CuaDriver daemon alive → its screen-capture stream re-prompted Screen Recording (+audio) every cycle = infinite prompt loop. Fixed: read path no longer launches the daemon."
metadata: 
  node_type: memory
  type: project
---

**Bug (found 2026-06-20):** zWork's Settings page polls `/api/desktop/status` every ~2s (and on window focus). The backend's `desktop_status` route called `crate::cua::check_permissions(false)`, which called `client()` → `McpClient::connect()` → **launched the CuaDriver daemon and cached the connection**. So merely *viewing* Settings kept the daemon alive indefinitely. The daemon's cursor-overlay screen-capture stream requests **Screen Recording + audio** (ScreenCaptureKit) on every cycle while ungranted → an **infinite "record screen and audio" prompt loop** the moment Settings was open and the grant was missing. User saw this on alpha.16.

The prompts are attributed to **CuaDriver** (`com.trycua.driver`), NOT zWork — consistent with [[cua-driver-dependency-model]] (TCC grants live on the daemon identity). Related: [[cuadriver-cursor-overlay-energy-bug]] (same overlay render loop).

**Fix (applied in `sidecar-rust/src/cua/mod.rs`, pending on-device validation):**
- Added `static LAST_PERMS: Mutex<Option<PermissionStatus>>`.
- `check_permissions(false)` (read-only) now returns the cached state (or a clear "CuaDriver isn't running…" status) **without launching the daemon**. Polling can never trigger the loop.
- `check_permissions(true)` (Grant button) still launches + raises prompts + caches — a deliberate user action, not a loop.
- `start_session()` now calls `read_and_cache_perms(false)` to refresh the cache while the daemon is legitimately up for a real desktop task.

**How to apply / verify:**
- The daemon should be alive ONLY during an active desktop-control session or a deliberate Grant click — never from polling.
- Residual risk: the Grant path leaves the daemon cached (idle backstop tears it down after `ZWORK_IDLE_TEARDOWN_SECS`, default 1800). If a user clicks Grant but doesn't grant + walks away, the overlay could still re-prompt for up to that window. Granting Screen Recording to CuaDriver silences it (stream succeeds). A deeper harden (Grant → register-then-teardown + deep-link to System Settings, like `requestScreenRecording` already does) is deferred.
- Fastest relief for a user hitting the loop with the OLD build: grant Screen Recording to CuaDriver in System Settings (stream then succeeds, no re-prompt), or `pkill -f CuaDriver` / quit zWork.
- Note: a read-only status check can no longer report fresh driver state without a prior Grant/session — the Settings badge is stale ("not running") until Grant is clicked. Acceptable trade-off vs. the prompt loop.
