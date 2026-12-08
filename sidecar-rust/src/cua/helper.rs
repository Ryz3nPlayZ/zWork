//! zWork Desktop Control: the desktop-control helper app shipped inside
//! zWork.app on macOS (`Contents/Helpers/CuaDriver.app`, shown to the user as
//! "zWork Desktop Control", bundle id `com.zwork.desktop.control`). It holds
//! the Accessibility and Screen Recording grants, so it is the one row the
//! user sees in Privacy & Security.
//!
//! The backend runs it directly on a private socket; nothing here ever opens
//! a CuaDriver.app from /Applications or ~/Applications.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const REL_BIN: &str = "Contents/MacOS/cua-driver";

/// The helper app bundle, if this build has one.
/// Order: `ZWORK_DESKTOP_HELPER` (path to the .app), then the copy inside the
/// zWork.app we run from, then the dev copy `app/src-tauri/helpers` that
/// `scripts/build-desktop-helper.sh` builds.
pub(crate) fn app() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    if let Some(p) = std::env::var_os("ZWORK_DESKTOP_HELPER") {
        let p = PathBuf::from(p);
        return p.join(REL_BIN).exists().then_some(p);
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().skip(1).find_map(|dir| {
        [
            dir.join("Helpers/CuaDriver.app"),
            dir.join("app/src-tauri/helpers/CuaDriver.app"),
        ]
        .into_iter()
        .find(|p| p.join(REL_BIN).exists())
    })
}

pub(crate) fn binary() -> Option<PathBuf> {
    app().map(|a| a.join(REL_BIN))
}

/// The helper's private socket. `ZWORK_DESKTOP_SOCKET` overrides it so tests
/// never touch the one the owner's running zWork uses.
pub(crate) fn socket() -> PathBuf {
    std::env::var_os("ZWORK_DESKTOP_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("zwork-desktop-control.sock"))
}

/// No update checks or telemetry from the helper, ever.
pub(crate) fn quiet(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    cmd.env("CUA_DRIVER_RS_UPDATE_CHECK", "false")
        .env("CUA_DRIVER_RS_TELEMETRY_ENABLED", "false")
}

/// Is the helper listening on our socket? Never starts it.
pub(crate) fn daemon_up() -> bool {
    std::os::unix::net::UnixStream::connect(socket()).is_ok()
}

/// Start the helper on our socket unless it is already listening, and wait
/// until it accepts connections.
pub(crate) async fn ensure_daemon() -> Result<(), String> {
    static START: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one_at_a_time = START.lock().await;
    if daemon_up() {
        return Ok(());
    }
    let bin = binary().ok_or("Desktop control isn't included in this copy of zWork.")?;
    let sock = socket();
    let _ = std::fs::remove_file(&sock); // a stale socket file from a crash
    quiet(&mut tokio::process::Command::new(&bin))
        .arg("serve")
        .arg("--socket")
        .arg(&sock)
        .arg("--no-permissions-gate")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Desktop control couldn't start: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if daemon_up() {
            tracing::info!("[desktop] helper started on {}", sock.display());
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err("Desktop control did not respond within 10s of starting.".into())
}

/// Stop the helper on our socket. Best-effort and idempotent.
pub(crate) async fn stop_daemon() {
    let Some(bin) = binary() else { return };
    let sock = socket();
    if !sock.exists() {
        return;
    }
    let _ = quiet(&mut tokio::process::Command::new(bin))
        .arg("stop")
        .arg("--socket")
        .arg(&sock)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await;
}

/// Ask the helper app itself about its grants, as its own process (so macOS
/// attributes the check, and any prompt, to "zWork Desktop Control").
/// `request: false` only reads; it never shows anything and needs no running
/// helper. `request: true` asks macOS for the first missing permission,
/// Accessibility before Screen Recording: one system prompt per call at most.
/// Returns the route's `structuredContent`.
pub(crate) async fn permission_route(request: bool) -> Result<Value, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let app = app().ok_or("Desktop control isn't included in this copy of zWork.")?;
    // The helper only writes into a file that already exists in its own temp
    // dir and belongs to the user alone.
    let file = std::env::temp_dir().join(format!(
        "cua-driver-permissions-{}.json",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(|e| format!("couldn't prepare the permission check: {e}"))?;
    let result = run_route(&app, &file, request).await;
    let _ = std::fs::remove_file(&file);
    result
}

async fn run_route(app: &Path, file: &Path, request: bool) -> Result<Value, String> {
    let mut cmd = tokio::process::Command::new("/usr/bin/open");
    // -n: a fresh process, so Screen Recording is read now, not as cached at
    // some earlier launch. -g: don't bring anything to the front.
    cmd.arg("-n").arg("-g").arg(app).arg("--args")
        .arg("__permissions-host-request")
        .arg("--result-file")
        .arg(file);
    if !request {
        cmd.arg("--status-only");
    }
    let status = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await
        .map_err(|e| format!("couldn't run the permission check: {e}"))?;
    if !status.success() {
        return Err(format!("the permission check didn't start ({status})"));
    }
    let deadline = Instant::now() + Duration::from_secs(if request { 30 } else { 10 });
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(file) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                return Ok(v.get("structuredContent").cloned().unwrap_or(v));
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err("the permission check did not answer in time".into())
}
