// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
#[path = "capture.rs"]
mod capture;
mod dictation;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Manager, RunEvent, WindowEvent};
use tauri::tray::{TrayIconBuilder, MouseButton, MouseButtonState, TrayIconEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as AutostartExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri_plugin_process::init as process_init;
use tauri_plugin_shell::process::{CommandChild, CommandEvent};

// shortcut: the desktop companion is hidden until it's finished; mirrors COMPANION_ENABLED in companionBus.ts.
const COMPANION_ENABLED: bool = false;

/// Currently registered overlay shortcut.
fn overlay_shortcut() -> &'static Mutex<Option<Shortcut>> {
    static INSTANCE: OnceLock<Mutex<Option<Shortcut>>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(None))
}
use tauri_plugin_shell::ShellExt;
use tauri_plugin_updater::Builder as UpdaterBuilder;

/// Opens quick control's bar from any app (Cmd+Shift+Space on a Mac, Ctrl+Shift+Space elsewhere).
/// shortcut: fixed for now; make it a setting like the overlay's when someone needs another.
const PILOT_SHORTCUT: &str = "CommandOrControl+Shift+Space";

fn pilot_shortcut() -> &'static Option<Shortcut> {
    static INSTANCE: OnceLock<Option<Shortcut>> = OnceLock::new();
    INSTANCE.get_or_init(|| PILOT_SHORTCUT.parse().ok())
}

/// The shortcut toggles the bar: a second press while it's in front puts it away.
fn toggle_pilot(app: &tauri::AppHandle) {
    use tauri::Emitter;
    let Some(bar) = app.get_webview_window("pilot") else { return };
    if bar.is_visible().unwrap_or(false) && bar.is_focused().unwrap_or(false) {
        let _ = bar.hide();
        if let Some(pointer) = app.get_webview_window("pointer") {
            let _ = pointer.hide();
        }
        return;
    }
    let _ = bar.show();
    let _ = bar.set_focus();
    let _ = app.emit_to("pilot", "pilot-summon", ());
}

enum BackendChild {
    Packaged(CommandChild),
}

impl BackendChild {
    fn pid(&self) -> u32 {
        let BackendChild::Packaged(child) = self;
        child.pid()
    }

    /// Force-stops the backend (SIGKILL on macOS and Linux). Logs `why` first,
    /// so a signal 9 in backend.log with no line before it came from outside
    /// zWork (macOS ending it for memory, or a force quit).
    fn shutdown(self, why: &str) {
        let BackendChild::Packaged(child) = self;
        append_log(&format!("Stopping backend pid={} ({why})", child.pid()));
        // Windows: killing the backend alone leaves its connectors (node),
        // shell commands and the desktop driver running; take the tree.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let out = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &child.pid().to_string()])
                .stdin(Stdio::null())
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                .output();
            log_taskkill_failure(&format!("pid {}", child.pid()), &out);
        }
        let _ = child.kill();
        // Clean the backend's PID lock so the next spawn doesn't refuse to
        // start ("already running").
        let pid_path = zwork_sidecar_home().join("state").join("backend.pid");
        let _ = std::fs::remove_file(&pid_path);
    }
}

struct BackendState {
    child: Option<BackendChild>,
    /// When the current child was last spawned. Used to avoid killing a
    /// freshly started backend before it has time to bind to the port.
    spawned_at: Option<Instant>,
    /// Set once zWork is quitting, so a backend that exits then stays down.
    quitting: bool,
    /// Respawns in a row after the backend exited on its own soon after starting.
    crash_respawns: u32,
}

impl BackendState {
    fn new() -> Self {
        BackendState { child: None, spawned_at: None, quitting: false, crash_respawns: 0 }
    }
}

/// Waits before each respawn after the backend exits on its own. After the
/// last one it stays down: the window shows its usual "can't reach" error, and
/// a request from the window (ensure_backend / restart_backend) can still start it.
const RESPAWN_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30)];

/// A backend that ran this long before exiting wasn't crash-looping, so the
/// backoff starts over.
const RESPAWN_RESET_AFTER: Duration = Duration::from_secs(120);

/// What to do when the backend exits on its own. Returns the wait before a
/// respawn (None: stay down) and the new count of crash respawns.
fn respawn_plan(quitting: bool, crash_respawns: u32, lived: Option<Duration>) -> (Option<Duration>, u32) {
    if quitting {
        return (None, crash_respawns);
    }
    let so_far = if lived.is_some_and(|l| l >= RESPAWN_RESET_AFTER) { 0 } else { crash_respawns };
    match RESPAWN_DELAYS.get(so_far as usize) {
        Some(d) => (Some(*d), so_far + 1),
        None => (None, so_far),
    }
}

/// Managed handle to the Python or packaged backend process.
struct Backend(Mutex<BackendState>);

/// Per-run token authenticating requests to the local sidecar. Minted at app
/// launch, passed to the sidecar as `ZWORK_SIDECAR_TOKEN`, and exposed to the
/// frontend via the `get_sidecar_token` command.
struct SidecarToken(String);

fn sidecar_token(app: &tauri::AppHandle) -> String {
    app.try_state::<SidecarToken>()
        .map(|token| token.0.clone())
        .unwrap_or_default()
}

fn zwork_data_dir() -> PathBuf {
    if let Ok(v) = std::env::var("ZWORK_HOME") {
        return PathBuf::from(v);
    }
    // Windows hides a Store app's AppData writes from other programs, so Chrome
    // and Word could not open what zWork puts there.
    if is_store_install() {
        if let Some(home) = dirs::home_dir() {
            return home.join(".zwork");
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("zWork")
}

/// Installed from the Microsoft Store (MSIX): the Store updates it, and login
/// start goes through the package's startup task.
#[tauri::command]
fn is_store_install() -> bool {
    cfg!(windows)
        && std::env::current_exe().is_ok_and(|p| p.components().any(|c| c.as_os_str() == "WindowsApps"))
}

/// The package's startup task; the id matches windows/AppxManifest.xml.
#[cfg(windows)]
fn store_startup_task() -> windows::core::Result<windows::ApplicationModel::StartupTask> {
    windows::ApplicationModel::StartupTask::GetAsync(&"zWorkStartup".into())?.get()
}

#[cfg(windows)]
fn store_startup_on(state: windows::ApplicationModel::StartupTaskState) -> bool {
    use windows::ApplicationModel::StartupTaskState as S;
    state == S::Enabled || state == S::EnabledByPolicy
}

fn zwork_sidecar_home() -> PathBuf {
    zwork_data_dir().join("state")
}

fn append_log(msg: &str) {
    use std::io::Write;

    let mut base = zwork_data_dir();
    let _ = std::fs::create_dir_all(&base);
    base.push("backend.log");

    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(base)
    {
        let _ = writeln!(f, "[{}] {}", timestamp(), msg);
    }
}

/// What a health probe found. `Busy` (the port took the connection but no
/// answer came in time) is kept apart from `Down`: a backend deep in a heavy
/// turn is alive, and killing it ends every chat that is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Health {
    Healthy,
    /// Nothing listening, the connection dropped, or a reply that isn't ours
    /// (wrong token from an orphan backend, an error status).
    Down,
    /// Connected, but no reply within the timeout.
    Busy,
}

fn backend_health(token: &str) -> Health {
    // Use a generous timeout so slow-but-alive backends aren't killed mid-stream.
    probe_health("127.0.0.1:8787", token, Duration::from_secs(5))
}

fn probe_health(addr: &str, token: &str, timeout: Duration) -> Health {
    let Ok(sock) = addr.parse() else { return Health::Down };
    let mut stream = match TcpStream::connect_timeout(&sock, timeout) {
        Ok(stream) => stream,
        Err(_) => return Health::Down,
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    // The sidecar rejects requests without the per-run token (401).
    let request =
        format!("GET /api/health HTTP/1.0\r\nHost: 127.0.0.1\r\nx-zwork-token: {token}\r\n\r\n");
    if let Err(e) = stream.write_all(request.as_bytes()) {
        return if is_timeout(&e) { Health::Busy } else { Health::Down };
    }

    let mut buf = [0_u8; 128];
    let n = match stream.read(&mut buf) {
        Ok(0) => return Health::Down,
        Err(e) => return if is_timeout(&e) { Health::Busy } else { Health::Down },
        Ok(n) => n,
    };
    let ok = std::str::from_utf8(&buf[..n])
        .map(|head| head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200"))
        .unwrap_or(false);
    if ok { Health::Healthy } else { Health::Down }
}

/// Asks the backend to save replies it is still streaming, and waits for the
/// answer (at most `timeout`). Called on quit, right before the backend is
/// force-stopped: it saves streamed text in batches, so without this the
/// last second or two of a reply in progress would be lost.
fn save_live_replies(addr: &str, token: &str, timeout: Duration) -> bool {
    let Ok(sock) = addr.parse() else { return false };
    let Ok(mut stream) = TcpStream::connect_timeout(&sock, timeout) else { return false };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = format!(
        "POST /api/live-replies/save HTTP/1.0\r\nHost: 127.0.0.1\r\nx-zwork-token: {token}\r\nContent-Length: 0\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0_u8; 128];
    match stream.read(&mut buf) {
        Ok(n) if n > 0 => std::str::from_utf8(&buf[..n])
            .map(|head| head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200"))
            .unwrap_or(false),
        _ => false,
    }
}

/// Saves replies in progress before the backend is stopped on purpose (quit,
/// restart). A hung backend just times out after 2 s and is stopped anyway.
fn save_before_stop(token: &str) {
    if !save_live_replies("127.0.0.1:8787", token, Duration::from_secs(2)) {
        append_log("Couldn't save replies in progress before stopping the backend");
    }
}

/// Whether `restart_backend` should replace the backend. A healthy one is
/// left alone; Busy and Down are restarted as the window asked.
/// `force` is for a backend that answers health checks but can't serve chats.
/// A forced restart skips a backend started under FORCED_RESTART_GRACE ago:
/// two chats that time out together would otherwise kill each other's fresh one.
fn restart_needed(health: Health, force: bool, age: Option<Duration>) -> bool {
    let fresh = age.is_some_and(|a| a < FORCED_RESTART_GRACE);
    (force && !fresh) || health != Health::Healthy
}

const FORCED_RESTART_GRACE: Duration = Duration::from_secs(20);

fn is_timeout(e: &std::io::Error) -> bool {
    // Windows reports a read timeout as TimedOut, Unix as WouldBlock.
    matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
}

#[cfg(test)]
mod respawn_tests {
    use super::*;

    #[test]
    fn backs_off_then_gives_up() {
        let quick = Some(Duration::from_secs(3));
        let mut count = 0;
        let mut waits = vec![];
        for _ in 0..4 {
            let (wait, c) = respawn_plan(false, count, quick);
            waits.push(wait.map(|w| w.as_secs()));
            count = c;
        }
        assert_eq!(waits, vec![Some(1), Some(5), Some(30), None]);
        assert_eq!(count, 3);
    }

    #[test]
    fn a_long_run_starts_the_backoff_over() {
        assert_eq!(respawn_plan(false, 3, Some(Duration::from_secs(600))), (Some(Duration::from_secs(1)), 1));
        // Unknown start time counts as a quick exit.
        assert_eq!(respawn_plan(false, 3, None), (None, 3));
    }

    #[test]
    fn never_respawns_while_quitting() {
        for count in 0..4 {
            assert_eq!(respawn_plan(true, count, Some(Duration::from_secs(600))).0, None);
        }
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn restart_skips_a_healthy_backend() {
        assert!(!restart_needed(Health::Healthy, false, None));
        assert!(restart_needed(Health::Busy, false, None));
        assert!(restart_needed(Health::Down, false, None));
    }

    #[test]
    fn forced_restart_restarts_even_a_healthy_backend() {
        for h in [Health::Healthy, Health::Busy, Health::Down] {
            assert!(restart_needed(h, true, None));
            assert!(restart_needed(h, true, Some(Duration::from_secs(21))));
        }
    }

    #[test]
    fn forced_restart_spares_a_backend_started_moments_ago() {
        let young = Some(Duration::from_secs(5));
        assert!(!restart_needed(Health::Healthy, true, young));
        assert!(!restart_needed(Health::Healthy, true, Some(FORCED_RESTART_GRACE - Duration::from_millis(1))));
        assert!(restart_needed(Health::Healthy, true, Some(FORCED_RESTART_GRACE)));
        // A young backend that doesn't answer at all is still replaced.
        assert!(restart_needed(Health::Down, true, young));
    }

    #[test]
    fn nothing_listening_is_down() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        drop(l);
        assert_eq!(probe_health(&addr, "t", Duration::from_millis(300)), Health::Down);
    }

    #[test]
    fn silent_listener_is_busy_not_down() {
        // Accepts (the kernel backlog does) but never answers: a backend
        // whose workers are all tied up.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        assert_eq!(probe_health(&addr, "t", Duration::from_millis(300)), Health::Busy);
        drop(l);
    }

    #[test]
    fn ok_and_error_replies() {
        for (reply, want) in [
            ("HTTP/1.1 200 OK\r\n\r\n{}", Health::Healthy),
            ("HTTP/1.1 401 Unauthorized\r\n\r\n", Health::Down),
        ] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = l.local_addr().unwrap().to_string();
            let t = std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                let _ = s.write_all(reply.as_bytes());
            });
            assert_eq!(probe_health(&addr, "t", Duration::from_secs(2)), want);
            t.join().unwrap();
        }
    }

    #[test]
    fn quit_asks_the_backend_to_save_replies_in_progress() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 512];
            let n = s.read(&mut buf).unwrap();
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n{}");
            String::from_utf8_lossy(&buf[..n]).to_string()
        });
        assert!(save_live_replies(&addr, "tok", Duration::from_secs(2)));
        let request = t.join().unwrap();
        assert!(request.starts_with("POST /api/live-replies/save "), "{request}");
        assert!(request.contains("x-zwork-token: tok\r\n"), "{request}");

        // A backend that is already gone doesn't hold up quitting.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        drop(l);
        assert!(!save_live_replies(&addr, "tok", Duration::from_millis(300)));
    }
}

fn timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

#[cfg(target_os = "linux")]
fn configure_linux_webview_env() {
    // When the AppImage was patched at build time (patch-linux-appimage.sh),
    // system WebKitGTK is used instead of the bundled Ubuntu version.
    // System WebKitGTK works natively with the host's Mesa/EGL, so no
    // software rendering overrides are needed.
    if std::env::var_os("ZWORK_SYSTEM_WEBKIT").is_some() {
        // Patched AppImage using system WebKitGTK — skip software
        // rendering overrides, but still force X11 on Wayland to
        // avoid EGL_BAD_PARAMETER on Intel GPUs.
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            std::env::set_var("GDK_BACKEND", "x11");
        }

        // Force WebKitGTK to use system/host paths for its helper binaries
        // since they were removed from the AppImage bundle. We scan the host system
        // for standard WebKitGTK directories containing WebKitNetworkProcess.
        let candidates = [
            "/usr/lib/webkit2gtk-4.1",
            "/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1",
            "/usr/lib/aarch64-linux-gnu/webkit2gtk-4.1",
            "/usr/libexec/webkit2gtk-4.1",
            "/usr/lib/webkit2gtk-4.0",
            "/usr/lib/x86_64-linux-gnu/webkit2gtk-4.0",
            "/usr/libexec/webkit2gtk-4.0",
            "/usr/lib/webkitgtk-6.0",
            "/usr/lib/x86_64-linux-gnu/webkitgtk-6.0",
        ];

        let mut found = false;
        for path_str in &candidates {
            let path = std::path::Path::new(path_str);
            if path.join("WebKitNetworkProcess").exists() {
                std::env::set_var("WEBKIT_EXEC_PATH", path_str);
                found = true;
                break;
            }
        }

        if !found {
            std::env::remove_var("WEBKIT_EXEC_PATH");
        }
        return;
    }

    // Fallback for unpatched AppImages still using bundled WebKitGTK:
    // force software rendering to prevent EGL_BAD_PARAMETER crashes on
    // non-Ubuntu distros where the bundled Ubuntu libs are incompatible
    // with the system's Mesa EGL stack.
    std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
    std::env::set_var("GSK_RENDERER", "cairo");

    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        std::env::set_var("GDK_BACKEND", "x11");
    }
}

#[cfg(not(target_os = "linux"))]
fn configure_linux_webview_env() {}

fn start_packaged_backend(app: &tauri::AppHandle) -> Option<BackendChild> {
    let mut sidecar = match app.shell().sidecar("zwork-backend") {
        Ok(cmd) => cmd,
        Err(err) => {
            append_log(&format!("sidecar lookup failed: {err}"));
            return None;
        }
    };

    // Point the backend at its bundled resources dir so it can locate the
    // bundled zWork-Skills (and other resources) inside the packaged app.
    if let Ok(res) = app.path().resource_dir() {
        sidecar = sidecar.env("ZWORK_RESOURCES", res.display().to_string());
    }

    sidecar = sidecar
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("ZWORK_HOME", zwork_sidecar_home().display().to_string());

    // `tauri dev` serves the webview from Vite, not tauri://localhost, so the
    // sidecar's CORS allowlist has to admit that origin too. Release builds
    // never set this.
    #[cfg(debug_assertions)]
    {
        sidecar = sidecar.env("ZWORK_DEV_ORIGIN", "http://127.0.0.1:1420");
    }

    // The agent works from its workspace. A Finder launch inherits `/`, which
    // the backend already settles, but a Windows or Linux launch inherits the
    // install folder, which it can't tell apart from a folder the user chose.
    let workspace = zwork_sidecar_home().join("workspace");
    if std::fs::create_dir_all(&workspace).is_ok() {
        sidecar = sidecar.current_dir(workspace);
    }

    // Per-run token the sidecar requires on every request (except /ws).
    if let Some(token) = app.try_state::<SidecarToken>() {
        sidecar = sidecar.env("ZWORK_SIDECAR_TOKEN", token.0.clone());
    }

    match sidecar.spawn() {
        Ok((mut rx, child)) => {
            append_log("Spawning packaged backend");
            let pid = child.pid();
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                while let Some(event) = rx.recv().await {
                    match event {
                        CommandEvent::Stdout(line) => {
                            append_log(&format!(
                                "[backend stdout] {}",
                                String::from_utf8_lossy(&line)
                            ));
                        }
                        CommandEvent::Stderr(line) => {
                            append_log(&format!(
                                "[backend stderr] {}",
                                String::from_utf8_lossy(&line)
                            ));
                        }
                        CommandEvent::Terminated(t) => {
                            // code None + a signal = killed (9 = force-quit/out of memory, 15 = asked to stop).
                            append_log(&format!("Backend exited pid={pid} code={:?} signal={:?}", t.code, t.signal));
                        }
                        CommandEvent::Error(e) => append_log(&format!("Backend process error pid={pid}: {e}")),
                        _ => {}
                    }
                }
                append_log(&format!("Packaged backend output stream closed pid={pid}"));
                if let Some(backend) = app_handle.try_state::<Backend>() {
                    if let Ok(mut guard) = backend.0.lock() {
                        // Only the current child counts: a restart or quit takes the
                        // child out of the state before stopping it, so those never respawn.
                        if guard.child.as_ref().map(|c| c.pid()) == Some(pid) {
                            guard.child = None;
                            let lived = guard.spawned_at.map(|t| t.elapsed());
                            let (wait, count) = respawn_plan(guard.quitting, guard.crash_respawns, lived);
                            guard.crash_respawns = count;
                            match wait {
                                Some(wait) => {
                                    append_log(&format!("Backend exited on its own; starting it again in {}s ({count}/{})", wait.as_secs(), RESPAWN_DELAYS.len()));
                                    let app = app_handle.clone();
                                    std::thread::spawn(move || respawn_after(app, wait));
                                }
                                None if !guard.quitting => append_log("Backend keeps exiting; leaving it stopped until the window asks for it"),
                                None => {}
                            }
                        }
                    }
                }
            });
            Some(BackendChild::Packaged(child))
        }
        Err(err) => {
            append_log(&format!("Packaged sidecar spawn failed: {err}"));
            None
        }
    }
}

/// The delayed half of a respawn. Skips it if zWork started quitting or
/// something else (the window, the watchdog) already started a backend.
fn respawn_after(app: tauri::AppHandle, wait: Duration) {
    std::thread::sleep(wait);
    let Some(backend) = app.try_state::<Backend>() else { return };
    let Ok(mut guard) = backend.0.lock() else { return };
    if guard.quitting || guard.child.is_some() {
        return;
    }
    if backend_health(&sidecar_token(&app)) == Health::Healthy {
        return;
    }
    kill_stale_on_port(8787);
    guard.child = spawn_backend(&app);
    if guard.child.is_some() {
        guard.spawned_at = Some(Instant::now());
    }
}

fn kill_stale_on_port(port: u16) {
    let port_str = port.to_string();
    // Kill stale backend processes still bound to the backend port. Only PIDs
    // whose process command contains "zwork-backend" are killed — blindly
    // SIGKILLing whatever holds the port could take out an unrelated user
    // process that happened to bind it.
    let mut cmd = if cfg!(windows) {
        // No sh/fuser/lsof on Windows. zWork runs one backend per user and
        // our own child is already stopped here, so any zwork-backend.exe
        // left is an orphan (an update or crash exited zWork without it).
        let mut c = Command::new("taskkill");
        c.args(["/F", "/IM", "zwork-backend.exe"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    } else if cfg!(target_os = "linux") {
        let mut c = Command::new("sh");
        c.arg("-c").arg(format!(
            "for pid in $(fuser {port_str}/tcp 2>/dev/null); do \
               ps -p \"$pid\" -o comm= 2>/dev/null | grep -q zwork-backend \
                 && kill -9 \"$pid\" 2>/dev/null && echo \"$pid\"; \
             done; true"
        ));
        c
    } else {
        // macOS / BSD: lsof -ti :PORT, filtered to zwork-backend processes.
        let mut c = Command::new("sh");
        c.arg("-c").arg(format!(
            "for pid in $(lsof -ti :{port_str} 2>/dev/null); do \
               ps -p \"$pid\" -o comm= 2>/dev/null | grep -q zwork-backend \
                 && kill -9 \"$pid\" 2>/dev/null && echo \"$pid\"; \
             done; true"
        ));
        c
    };
    cmd.stdin(Stdio::null());
    let out = cmd.output();
    if cfg!(windows) {
        log_taskkill_failure("zwork-backend.exe", &out);
    }
    if let Ok(out) = out {
        let pids = String::from_utf8_lossy(&out.stdout);
        let pids: Vec<&str> = pids.split_whitespace().collect();
        if !pids.is_empty() && !cfg!(windows) {
            append_log(&format!("Stopped leftover backend pid={} on port {port}", pids.join(",")));
        }
    }
    // Brief pause so the kernel releases the port before we bind.
    std::thread::sleep(Duration::from_millis(300));
}

/// taskkill's result goes to backend.log when it fails, so a backend that
/// outlives a stop on Windows leaves a reason behind. Exit code 128 ("no such
/// process") is the normal case for a backend that already exited.
fn log_taskkill_failure(target: &str, out: &std::io::Result<std::process::Output>) {
    match out {
        Err(e) => append_log(&format!("taskkill {target} did not run: {e}")),
        Ok(o) if !o.status.success() && o.status.code() != Some(128) => append_log(&format!(
            "taskkill {target} failed ({}): {}",
            o.status,
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Ok(_) => {}
    }
}

/// Spawn a backend without cleaning the port. Used during normal operation
/// where the previous child is shut down via its PID before calling this.
const AT_LOGIN_ARG: &str = "--at-login";

/// The last zwork:// link the app was opened with, until the window takes it.
/// Held here because a cold start delivers the link before the page listens.
fn pending_link() -> &'static Mutex<Option<String>> {
    static P: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

/// Keep the newest zwork:// link, bring the window up and tell the page.
fn open_link<R: tauri::Runtime>(app: &tauri::AppHandle<R>, urls: Vec<String>) {
    use tauri::Emitter;
    let Some(url) = urls.into_iter().rev().find(|u| u.starts_with("zwork://")) else { return };
    *pending_link().lock().unwrap_or_else(|e| e.into_inner()) = Some(url);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    let _ = app.emit_to("main", "deep-link", ());
}

/// The tray's meeting item, kept so the page can relabel it while a recording runs.
static TRAY_MEETING: OnceLock<tauri::menu::MenuItem<tauri::Wry>> = OnceLock::new();
const TRAY_RECORD: &str = "Record a meeting";
const TRAY_STOP: &str = "Stop and write notes";

/// The page owns the recorder (it holds the microphone), so it says when one starts and stops.
#[tauri::command]
fn set_tray_recording(recording: bool) {
    if let Some(item) = TRAY_MEETING.get() {
        let _ = item.set_text(if recording { TRAY_STOP } else { TRAY_RECORD });
    }
}

/// The page asks for the waiting link once it can show it; each link is handed over once.
#[tauri::command]
fn take_deep_link() -> Option<String> {
    pending_link().lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn spawn_backend(app: &tauri::AppHandle) -> Option<BackendChild> {
    // Remove stale PID lock so the new backend won't refuse to start.
    // This handles the case where a previous backend was killed (SIGKILL,
    // crash, relaunch) without cleaning up its PID file.
    let pid_path = zwork_sidecar_home().join("state").join("backend.pid");
    let _ = std::fs::remove_file(&pid_path);
    start_packaged_backend(app)
}

/// Initial spawn at app startup: clean up any leftover backend from a
/// previous run before starting a fresh one.
fn spawn_backend_initial(app: &tauri::AppHandle) -> Option<BackendChild> {
    kill_stale_on_port(8787);
    spawn_backend(app)
}

/// Start the backend if it is down. A `Busy` backend (alive, slow to answer)
/// is only restarted when `restart_busy` is set: the UI asks this on almost
/// every request, and one slow answer during a heavy turn must not kill every
/// running chat. The watchdog sets it after the backend stays silent for
/// minutes.
fn ensure_backend_running(
    app: &tauri::AppHandle,
    backend: &Backend,
    restart_busy: bool,
) -> Result<bool, String> {
    let token = sidecar_token(app);
    let first = backend_health(&token);
    if first == Health::Healthy {
        return Ok(true);
    }

    let mut guard = backend
        .0
        .lock()
        .map_err(|_| "backend state lock poisoned".to_string())?;

    if first == Health::Busy && !restart_busy && guard.child.is_some() {
        return Ok(false);
    }

    // Re-check after acquiring the lock — another thread may have spawned
    // a healthy backend while we were waiting.
    if backend_health(&token) == Health::Healthy {
        return Ok(true);
    }

    // Don't kill a freshly spawned backend before it has time to bind.
    // A cold start on a slow machine can take 20+ seconds. However, if the
    // process has already terminated/crashed, bypass this check.
    let is_fresh = if let Some(spawned_at) = guard.spawned_at {
        spawned_at.elapsed() < Duration::from_secs(45)
    } else {
        false
    };

    // The packaged backend's child handle is cleared by its output-stream task
    // when the process exits, so an absent child means the backend died.
    let is_dead = guard.child.is_none();

    if is_fresh && !is_dead {
        return Ok(false);
    }

    if let Some(child) = guard.child.take() {
        save_before_stop(&token);
        child.shutdown("health check failed");
    }
    // Kill any orphan processes on the port before spawning a new one.
    kill_stale_on_port(8787);
    guard.child = spawn_backend(app);
    if guard.child.is_some() {
        guard.spawned_at = Some(Instant::now());
    }
    Ok(guard.child.is_some())
}

/// Watchdog checks this many times in a row with no answer before it treats a
/// connected backend as hung (30s apart, so about two minutes).
const BUSY_CHECKS_BEFORE_RESTART: u32 = 4;

fn start_backend_watchdog(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut busy_streak = 0u32;
        loop {
            std::thread::sleep(Duration::from_secs(30));
            let Some(backend) = app.try_state::<Backend>() else { continue };
            let token = sidecar_token(&app);
            match backend_health(&token) {
                Health::Healthy => busy_streak = 0,
                Health::Busy => {
                    busy_streak += 1;
                    append_log(&format!(
                        "Backend watchdog: backend connected but did not answer ({busy_streak}/{BUSY_CHECKS_BEFORE_RESTART})"
                    ));
                    if busy_streak >= BUSY_CHECKS_BEFORE_RESTART {
                        append_log("Backend watchdog: backend hung, restarting it");
                        busy_streak = 0;
                        let _ = ensure_backend_running(&app, &backend, true);
                    }
                }
                Health::Down => {
                    busy_streak = 0;
                    // One retry after a short pause before restarting.
                    append_log("Backend watchdog: first health check failed, retrying...");
                    std::thread::sleep(Duration::from_secs(3));
                    if backend_health(&token) == Health::Healthy {
                        append_log("Backend watchdog: second health check passed, backend is alive");
                    } else if backend.0.lock().is_ok_and(|g| g.quitting || (g.child.is_none() && g.crash_respawns > 0)) {
                        // Quitting, or the backend exited on its own and the respawn
                        // backoff owns it (waiting, or gave up): restarting here would
                        // skip the backoff and loop every 30s. The window can still ask.
                    } else {
                        append_log("Backend watchdog: second health check failed, restarting backend");
                        let _ = ensure_backend_running(&app, &backend, false);
                    }
                }
            }
        }
    });
}

fn is_http_url(url: &str) -> bool {
    if let Some((scheme, rest)) = url.split_once("://") {
        let scheme = scheme.to_ascii_lowercase();
        (scheme == "http" || scheme == "https") && !rest.is_empty() && !rest.starts_with('/')
    } else {
        false
    }
}

/// Lets the window note things in backend.log, e.g. why it decided the backend was offline.
#[tauri::command]
fn log_event(msg: String) {
    append_log(&format!("[app] {}", msg.chars().take(500).map(|c| if c.is_control() { ' ' } else { c }).collect::<String>()));
}

/// Open a macOS Privacy & Security pane in System Settings. The Settings
/// permission UI uses this to deep-link the user to the right pane to grant
/// CuaDriver a permission the driver's own grant flow can't reliably raise
/// (Screen Recording). The pane name is validated; macOS opens it via `open`.
/// On Windows the microphone and speech panes open the matching page of
/// Windows Settings (the dictation hint links there); other names do nothing.
#[tauri::command]
fn open_macos_privacy_pane(pane: String) -> Result<(), String> {
    let url = match pane.as_str() {
        "accessibility" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        }
        "screen_recording" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        }
        "microphone" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        "speech_recognition" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_SpeechRecognition"
        }
        other => return Err(format!("unknown privacy pane: {other}")),
    };
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .status()
            .map_err(|e| format!("failed to open System Settings: {e}"))?;
    }
    #[cfg(windows)]
    if let Some(page) = windows_settings_url(&pane) {
        Command::new("explorer")
            .arg(page)
            .spawn()
            .map_err(|e| format!("failed to open Windows Settings: {e}"))?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = url;
    }
    Ok(())
}

/// The Windows Settings page for a privacy pane, where Windows has one.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_settings_url(pane: &str) -> Option<&'static str> {
    match pane {
        "microphone" => Some("ms-settings:privacy-microphone"),
        "speech_recognition" => Some("ms-settings:privacy-speech"),
        _ => None,
    }
}

/// Start dictation with Windows' own speech recognizer; words arrive as
/// `dictation` events. Errors on macOS and Linux, which use the browser's.
/// `session` is the window's number for this run; events carry it back.
#[tauri::command]
async fn dictation_start(app: tauri::AppHandle, lang: String, session: u64) -> Result<(), String> {
    // May wait a moment for the previous session to let go of the mic.
    tauri::async_runtime::spawn_blocking(move || dictation::start(app, lang, session)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn dictation_stop(session: u64) {
    dictation::stop(session)
}

#[cfg(test)]
mod windows_settings_tests {
    #[test]
    fn dictation_hints_open_the_matching_windows_settings_page() {
        assert_eq!(super::windows_settings_url("microphone"), Some("ms-settings:privacy-microphone"));
        assert_eq!(super::windows_settings_url("speech_recognition"), Some("ms-settings:privacy-speech"));
        assert_eq!(super::windows_settings_url("screen_recording"), None);
    }
}

#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !is_http_url(&url) {
        return Err("only http(s) URLs may be opened externally".into());
    }
    app.shell().open(url, None).map_err(|err| err.to_string())
}

/// The Dock icon: "light" or "dark" pins that tile; anything else hands the Dock
/// back to the bundle's icon, which follows the system appearance on macOS 26.
/// shortcut: only the running app's Dock tile changes; Finder and Launchpad keep the bundle icon.
#[tauri::command]
fn set_app_icon(app: tauri::AppHandle, variant: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        app.run_on_main_thread(move || {
            use objc2::{AllocAnyThread, MainThreadMarker};
            use objc2_app_kit::{NSApplication, NSImage};
            use objc2_foundation::NSData;
            let Some(mtm) = MainThreadMarker::new() else { return };
            let bytes: Option<&'static [u8]> = match variant.as_str() {
                "light" => Some(include_bytes!("../icons/dock-light.png")),
                "dark" => Some(include_bytes!("../icons/dock-dark.png")),
                _ => None,
            };
            let image = bytes.and_then(|b| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(b)));
            unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(image.as_deref()) };
        })
        .map_err(|e| e.to_string())
    }
    // Windows: the taskbar and title icon come from the main window's icon.
    #[cfg(target_os = "windows")]
    {
        use tauri::Manager;
        let icon = match variant.as_str() {
            "light" => Some(tauri::include_image!("./icons/window-light.png")),
            "dark" => Some(tauri::include_image!("./icons/window-dark.png")),
            _ => app.default_window_icon().cloned(),
        };
        match (app.get_webview_window("main"), icon) {
            (Some(w), Some(icon)) => w.set_icon(icon).map_err(|e| e.to_string()),
            _ => Ok(()),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, variant);
        Ok(())
    }
}

/// List on-screen, layer-0 windows for the Share Window picker. macOS-only;
/// returns empty on other platforms. Uses CoreGraphics FFI directly so zWork
/// reads the window list under its own identity — no cua-driver dependency.
#[tauri::command]
fn list_windows_native() -> Vec<serde_json::Value> {
    #[cfg(target_os = "macos")]
    {
        capture::list_windows()
            .into_iter()
            .map(|w| {
                serde_json::json!({
                    "window_id": w.window_id,
                    "pid": w.pid,
                    "app_name": w.app_name,
                    "title": w.title,
                })
            })
            .collect()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// Capture a screenshot of a specific window (by CoreGraphics window_id) as a
/// base64 PNG data_url. macOS-only. Requires Screen Recording granted to zWork
/// itself. Returns `{ data_url, mime }` on success, `{ error }` on failure.
#[tauri::command]
fn capture_window_native(window_id: i64) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "macos")]
    {
        capture::capture_window(window_id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window_id;
        Err("Desktop capture is only available on macOS.".to_string())
    }
}

/// Whether zWork itself has Screen Recording permission (non-prompting). The UI
/// uses this to decide whether to prompt the user to open System Settings.
/// Distinct from the cua-driver's Screen Recording grant.
#[tauri::command]
fn screen_capture_preflight() -> bool {
    #[cfg(target_os = "macos")]
    {
        capture::screen_capture_granted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Trigger the native macOS "allow Screen Recording" prompt (prompting). macOS
/// only honors this on the app's first launch; the UI pairs it with a deep-link
/// to System Settings for re-grants. Returns the post-prompt permission state.
/// macOS-only; always false elsewhere.
#[tauri::command]
fn request_screen_capture() -> bool {
    #[cfg(target_os = "macos")]
    {
        capture::request_screen_capture()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[tauri::command]
async fn get_launch_at_login(app: tauri::AppHandle) -> bool {
    #[cfg(windows)]
    if is_store_install() {
        return store_startup_task().and_then(|t| t.State()).is_ok_and(store_startup_on);
    }
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
async fn set_launch_at_login(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    if is_store_install() {
        let task = store_startup_task().map_err(|e| e.to_string())?;
        if !enabled {
            return task.Disable().map_err(|e| e.to_string());
        }
        let state = task.RequestEnableAsync().and_then(|op| op.get()).map_err(|e| e.to_string())?;
        // Turned off in Task Manager: only the person can turn it back on.
        return if store_startup_on(state) { Ok(()) } else { Err("Windows has this turned off".into()) };
    }
    let auto = app.autolaunch();
    if enabled { auto.enable() } else { auto.disable() }.map_err(|e| e.to_string())
}

/// A system notification (Settings › Notifications). The UI only sends one
/// while zWork's window is in the background.
#[tauri::command]
fn notify(app: tauri::AppHandle, title: String, body: String, sound: Option<bool>) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    // The plugin sends toasts under the installer's app id, which a Store
    // install doesn't have, so Windows would drop them.
    #[cfg(windows)]
    if is_store_install() {
        return store_notify(&title, &body).map_err(|e| e.to_string());
    }
    let mut n = app.notification().builder().title(title).body(body);
    if sound.unwrap_or(false) {
        n = n.sound("Default");
    }
    n.show().map_err(|e| e.to_string())
}

#[cfg(windows)]
fn store_notify(title: &str, body: &str) -> windows::core::Result<()> {
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastTemplateType};
    let xml = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
    let lines = xml.GetElementsByTagName(&"text".into())?;
    for (i, line) in [title, body].into_iter().enumerate() {
        lines.Item(i as u32)?.AppendChild(&xml.CreateTextNode(&line.into())?)?;
    }
    ToastNotificationManager::CreateToastNotifier()?.Show(&ToastNotification::CreateToastNotification(&xml)?)
}

/// The system's "choose a folder" window, for a project's folder. None when cancelled.
#[tauri::command]
async fn choose_folder(app: tauri::AppHandle, start_in: Option<String>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut picker = app.dialog().file().set_title("Choose the project's folder");
    if let Some(dir) = start_in.filter(|d| std::path::Path::new(d).is_dir()) {
        picker = picker.set_directory(dir);
    }
    tauri::async_runtime::spawn_blocking(move || picker.blocking_pick_folder())
        .await
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().to_string())
}

/// Largest text the save dialog writes: a crew member file is a few KB.
const SAVE_TEXT_MAX: usize = 1024 * 1024;

/// The suggested name in the save dialog, reduced to a bare file name so the
/// page can't point the dialog at another folder.
fn save_file_name(name: &str) -> String {
    std::path::Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.trim().trim_matches('.').is_empty())
        .unwrap_or("crew-member.md")
        .to_string()
}

#[cfg(test)]
mod save_file_name_tests {
    use super::save_file_name;

    #[test]
    fn keeps_a_plain_name() {
        assert_eq!(save_file_name("chief-of-staff.md"), "chief-of-staff.md");
    }

    #[test]
    fn drops_folders() {
        assert_eq!(
            save_file_name("../../.ssh/authorized_keys"),
            "authorized_keys"
        );
        assert_eq!(save_file_name("/etc/passwd"), "passwd");
    }

    #[test]
    fn falls_back_when_nothing_is_left() {
        assert_eq!(save_file_name(""), "crew-member.md");
        assert_eq!(save_file_name(".."), "crew-member.md");
        assert_eq!(save_file_name("folder/"), "folder");
        assert_eq!(save_file_name("..."), "crew-member.md");
        assert_eq!(save_file_name(" . "), "crew-member.md");
    }

    #[cfg(windows)]
    #[test]
    fn drops_windows_folders() {
        assert_eq!(save_file_name(r"..\..\Startup\run.md"), "run.md");
        assert_eq!(save_file_name(r"C:\Users\me\x.md"), "x.md");
    }
}

/// The system's "save" window for a small text file (a crew member saved as
/// a file). False when cancelled.
#[tauri::command]
async fn save_text_file(app: tauri::AppHandle, name: String, text: String) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    if text.len() > SAVE_TEXT_MAX {
        return Err("That's too big to save as a file.".into());
    }
    let picker = app
        .dialog()
        .file()
        .set_file_name(save_file_name(&name))
        .add_filter("Markdown", &["md"]);
    let Some(path) = tauri::async_runtime::spawn_blocking(move || picker.blocking_save_file())
        .await
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
    else {
        return Ok(false);
    };
    std::fs::write(&path, text).map_err(|e| format!("Couldn't save the file: {e}"))?;
    Ok(true)
}

// Both backend commands are async and do their work on a blocking thread.
// Tauri runs a plain `fn` command on the main thread, and these do network
// round trips (up to 10s against a busy backend), wait on the backend lock
// and spawn processes: on the main thread that froze the whole window, and
// the UI calls `ensure_backend` before almost every request.
#[tauri::command]
async fn ensure_backend(app: tauri::AppHandle) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let backend = app.state::<Backend>();
        ensure_backend_running(&app, &backend, false)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn restart_backend(app: tauri::AppHandle, force: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // The window asks for this when a chat stream drops before its first
        // event. If the backend still answers, the drop was elsewhere (sleep,
        // network blip): restarting would end every other running chat.
        // `force` comes after every retry failed: healthy but not serving chats.
        // Locked before the check, so two chats asking at once take turns and
        // the second sees the backend the first just started.
        let backend = app.state::<Backend>();
        let mut guard = backend
            .0
            .lock()
            .map_err(|_| "backend state lock poisoned".to_string())?;
        let token = sidecar_token(&app);
        let age = guard.spawned_at.map(|t| t.elapsed());
        if !restart_needed(backend_health(&token), force, age) {
            append_log("Restart asked for, but the backend is healthy or just started: leaving it running");
            return Ok(true);
        }
        if let Some(child) = guard.child.take() {
            save_before_stop(&token);
            child.shutdown("the window lost its connection and asked for a restart");
        }
        // Give the killed process a moment to release the port.
        std::thread::sleep(Duration::from_millis(300));
        guard.child = spawn_backend(&app);
        if guard.child.is_some() {
            guard.spawned_at = Some(Instant::now());
        }
        Ok(guard.child.is_some())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_sidecar_token(token: tauri::State<SidecarToken>) -> String {
    token.0.clone()
}

#[tauri::command]
async fn begin_desktop_auth(app: tauri::AppHandle, start_url: String) -> Result<String, String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|err| format!("failed to bind local auth callback: {err}"))?;
    let port = listener
        .local_addr()
        .map_err(|err| format!("failed to resolve auth callback port: {err}"))?
        .port();

    if !is_http_url(&start_url) {
        return Err("auth start_url must be an http(s) URL".into());
    }
    // Bind this sign-in attempt to a random nonce. The cloud API round-trips
    // it through the OAuth state and echoes it back on the localhost callback;
    // a callback without a matching nonce is rejected, so another local
    // process (or a website redirected to our listener) can't deliver its own
    // auth code into this window.
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let separator = if start_url.contains('?') { '&' } else { '?' };
    let launch_url = format!("{start_url}{separator}port={port}&nonce={nonce}");
    app.shell()
        .open(launch_url, None)
        .map_err(|err| format!("failed to open browser: {err}"))?;

    wait_for_sign_in(listener, nonce).await
}

/// The first answer that carries our code word. Browsers also open spare, empty
/// connections, and other programs may knock: none of those ends the sign-in.
async fn wait_for_sign_in(listener: tokio::net::TcpListener, nonce: String) -> Result<String, String> {
    let (tx, mut answers) = tauri::async_runtime::channel(1);
    let accepting = tauri::async_runtime::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (tx, nonce) = (tx.clone(), nonce.clone());
            tauri::async_runtime::spawn(async move {
                if let Some(answer) = answer_browser(socket, &nonce).await {
                    let _ = tx.send(answer).await;
                }
            });
        }
    });
    let answer = tokio::time::timeout(Duration::from_secs(240), answers.recv()).await;
    accepting.abort();
    answer
        .map_err(|_| "sign-in timed out".to_string())?
        .unwrap_or_else(|| Err("failed to accept auth callback".to_string()))
}

/// Show the browser its page. None when the request wasn't the answer to `nonce`.
async fn answer_browser(socket: tokio::net::TcpStream, nonce: &str) -> Option<Result<String, String>> {
    let mut request = vec![0u8; 8192];
    let size = loop {
        tokio::time::timeout(Duration::from_secs(15), socket.readable()).await.ok()?.ok()?;
        match socket.try_read(&mut request) {
            Ok(0) => return None,
            Ok(size) => break size,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => return None,
        }
    };

    let raw = String::from_utf8_lossy(&request[..size]);
    let path = raw
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");

    let query = path.split('?').nth(1).unwrap_or("");
    let mut code: Option<String> = None;
    let mut error_message: Option<String> = None;
    let mut callback_nonce: Option<String> = None;
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        let key = parts.next().unwrap_or("");
        let value = parts.next().unwrap_or("").replace('+', " ");
        let decoded = percent_decode(&value);
        match key {
            "code" if !decoded.is_empty() => code = Some(decoded),
            "error" if !decoded.is_empty() => error_message = Some(decoded),
            "nonce" if !decoded.is_empty() => callback_nonce = Some(decoded),
            _ => {}
        }
    }

    let nonce_ok = callback_nonce.as_deref() == Some(nonce);
    let ok = code.is_some() && error_message.is_none() && nonce_ok;
    let html = if ok {
        auth_callback_page(
            true,
            "You're signed in",
            "Head back to zWork to pick up where you left off. You can close this tab.",
        )
    } else {
        auth_callback_page(false, "Sign-in didn't finish", "Go back to zWork and try signing in again.")
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    let _ = tokio::time::timeout(Duration::from_secs(5), socket.writable()).await;
    let _ = socket.try_write(response.as_bytes());

    if !nonce_ok {
        return None;
    }
    Some(match error_message {
        Some(message) => Err(message),
        None => code.ok_or_else(|| "missing auth code".to_string()),
    })
}

/// Re-register the global overlay shortcut.
/// `shortcut_str` should be a Tauri-compatible shortcut like "Super+Alt+Space".
/// Pass empty string to unregister.
#[tauri::command]
async fn register_overlay_shortcut(app: tauri::AppHandle, shortcut_str: String) -> Result<String, String> {
    // Unregister the old shortcut
    {
        let old = overlay_shortcut().lock().unwrap().clone();
        if let Some(old_shortcut) = old {
            let _ = app.global_shortcut().unregister(old_shortcut);
        }
    }

    if shortcut_str.is_empty() {
        *overlay_shortcut().lock().unwrap() = None;
        return Ok("unregistered".to_string());
    }

    let shortcut: Shortcut = shortcut_str.parse().map_err(|e| format!("Invalid shortcut: {e}"))?;
    app.global_shortcut().register(shortcut)
        .map_err(|e| format!("Failed to register shortcut: {e}"))?;
    *overlay_shortcut().lock().unwrap() = Some(shortcut);
    Ok(shortcut_str)
}

/// Get the currently registered overlay shortcut string.
#[tauri::command]
async fn get_overlay_shortcut() -> String {
    overlay_shortcut()
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// The page the browser lands on after the OAuth round trip, in the app's own
/// look: paper and ink, the mark, one line of type. Self-contained, since it's
/// served straight off the callback socket.
fn auth_callback_page(ok: bool, title: &str, body: &str) -> String {
    let slats: String = (0..6)
        .map(|i| {
            format!(
                "<g transform=\"rotate({}) translate(0 -12.5)\"><rect x=\"-2.1\" y=\"-5.5\" width=\"4.2\" height=\"11\" rx=\"1.6\" transform=\"skewX(-18)\"/></g>",
                i * 60
            )
        })
        .collect();
    let badge = if ok {
        "<path d=\"M5 10.5l3.2 3.2L15 6.8\"/>"
    } else {
        "<path d=\"M6.5 6.5l7 7M13.5 6.5l-7 7\"/>"
    };
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · zWork</title>
<style>
  :root {{ --paper: 242 240 232; --raised: 246 244 236; --ink: 48 46 40; --muted: 110 106 96; --faint: 155 150 138; --line: 48 46 40 / .1; --tone: {tone}; color-scheme: light dark; }}
  @media (prefers-color-scheme: dark) {{
    :root {{ --paper: 22 22 24; --raised: 31 31 34; --ink: 236 236 234; --muted: 160 160 157; --faint: 108 108 106; --line: 236 236 234 / .1; }}
  }}
  * {{ box-sizing: border-box; }}
  html, body {{ height: 100%; margin: 0; }}
  body {{
    display: grid; place-items: center; padding: 24px;
    background: rgb(var(--paper));
    background-image: radial-gradient(rgb(var(--ink) / .05) 1px, transparent 1px);
    background-size: 22px 22px;
    color: rgb(var(--ink));
    font: 15px/1.6 "Inter Variable", Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif;
    -webkit-font-smoothing: antialiased;
  }}
  main {{
    width: 100%; max-width: 420px; padding: 40px 36px 34px; text-align: center;
    background: rgb(var(--raised)); border-radius: 24px;
    box-shadow: 0 0 0 1px rgb(var(--line)), 0 24px 60px -28px rgb(0 0 0 / .28);
    animation: rise .5s cubic-bezier(.2,.8,.2,1) both;
  }}
  .mark {{ position: relative; width: 64px; height: 64px; margin: 0 auto; color: rgb(var(--ink)); }}
  .mark svg {{ width: 64px; height: 64px; animation: turn 1.1s cubic-bezier(.2,.8,.2,1) both; }}
  .badge {{
    position: absolute; right: -6px; bottom: -4px; width: 26px; height: 26px; border-radius: 50%;
    display: grid; place-items: center; background: rgb(var(--tone)); box-shadow: 0 0 0 3px rgb(var(--raised));
    animation: pop .4s .45s cubic-bezier(.3,1.6,.5,1) both;
  }}
  .badge svg {{ width: 16px; height: 16px; fill: none; stroke: #fff; stroke-width: 2.2; stroke-linecap: round; stroke-linejoin: round; }}
  h1 {{ margin: 26px 0 8px; font-size: 26px; line-height: 1.2; font-weight: 600; letter-spacing: -.02em; }}
  p {{ margin: 0 auto; max-width: 30ch; color: rgb(var(--muted)); }}
  .foot {{ margin-top: 28px; padding-top: 18px; border-top: 1px solid rgb(var(--line)); font-size: 12.5px; color: rgb(var(--faint)); }}
  .foot b {{ font-weight: 600; color: rgb(var(--muted)); }}
  @keyframes rise {{ from {{ opacity: 0; transform: translateY(10px) scale(.985); }} }}
  @keyframes turn {{ from {{ opacity: 0; transform: rotate(-60deg) scale(.8); }} }}
  @keyframes pop {{ from {{ opacity: 0; transform: scale(.4); }} }}
  @media (prefers-reduced-motion: reduce) {{ main, .mark svg, .badge {{ animation: none; }} }}
</style>
</head>
<body>
<main>
  <div class="mark">
    <svg viewBox="0 0 40 40" aria-hidden="true"><g transform="translate(20 20)" fill="currentColor">{slats}</g></svg>
    <span class="badge"><svg viewBox="0 0 20 20" aria-hidden="true">{badge}</svg></span>
  </div>
  <h1>{title}</h1>
  <p>{body}</p>
  <div class="foot"><b>zWork</b> · your weekly paperwork, done</div>
</main>
</body>
</html>"##,
        tone = if ok { "34 150 92" } else { "200 72 60" },
    )
}

fn percent_decode(input: &str) -> String {
    let mut out = Vec::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            // Read the two hex bytes directly. The previous version sliced
            // `&input[i+1..i+3]`, which panics when the bytes after `%` fall
            // inside a multi-byte UTF-8 character (e.g. "%é").
            if let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod is_http_url_tests {
    use super::is_http_url;

    #[test]
    fn accepts_https_with_host() {
        assert!(is_http_url("https://example.com"));
        assert!(is_http_url("https://example.com/path?query=1"));
    }

    #[test]
    fn accepts_http_with_host() {
        assert!(is_http_url("http://example.com"));
        assert!(is_http_url("http://localhost:8080/foo"));
    }

    #[test]
    fn case_insensitive_scheme() {
        assert!(is_http_url("HTTPS://example.com"));
        assert!(is_http_url("Http://example.com"));
    }

    #[test]
    fn rejects_other_schemes() {
        // The whole point of the guard.
        assert!(!is_http_url("file:///etc/passwd"));
        assert!(!is_http_url("javascript:alert(1)"));
        assert!(!is_http_url("ftp://example.com"));
        assert!(!is_http_url("smb://attacker/share"));
        assert!(!is_http_url("vscode://settings"));
        assert!(!is_http_url("data:text/html,<script>alert(1)</script>"));
    }

    #[test]
    fn rejects_no_scheme() {
        assert!(!is_http_url(""));
        assert!(!is_http_url("example.com"));
        assert!(!is_http_url("/etc/passwd"));
    }

    #[test]
    fn rejects_empty_or_path_only_host() {
        // "http://" alone, or "http:///path" with no host, would be passed
        // straight to xdg-open and behave unpredictably.
        assert!(!is_http_url("http://"));
        assert!(!is_http_url("https://"));
        assert!(!is_http_url("http:///etc/passwd"));
    }
}

#[cfg(test)]
mod sign_in_tests {
    use super::*;
    use std::io::{Read, Write};

    fn ask(port: u16, path: &str) -> String {
        let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(c, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut page = String::new();
        c.read_to_string(&mut page).unwrap();
        page
    }

    #[test]
    fn a_spare_connection_or_a_stranger_does_not_end_the_sign_in() {
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let ours = nonce.clone();
        let (port_tx, port_rx) = std::sync::mpsc::channel();
        let waiting = std::thread::spawn(move || {
            tauri::async_runtime::block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                port_tx.send(listener.local_addr().unwrap().port()).unwrap();
                wait_for_sign_in(listener, nonce).await
            })
        });
        let port = port_rx.recv().unwrap();
        let _spare = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        assert!(ask(port, "/favicon.ico").contains("Sign-in didn't finish"));
        assert!(ask(port, "/?code=stolen&nonce=other").contains("Sign-in didn't finish"));
        assert!(ask(port, &format!("/?code=a%2Fb&nonce={ours}")).contains("You're signed in"));
        assert_eq!(waiting.join().unwrap(), Ok("a/b".to_string()));
    }
}

#[cfg(test)]
mod percent_decode_tests {
    use super::percent_decode;

    #[test]
    fn decodes_normal_escapes() {
        assert_eq!(percent_decode("hello%20world"), "hello world");
        assert_eq!(percent_decode("a%2Bb%3Dc"), "a+b=c");
    }

    #[test]
    fn passes_through_plain_ascii() {
        assert_eq!(percent_decode("foo=bar&baz=1"), "foo=bar&baz=1");
    }

    #[test]
    fn passes_through_invalid_escape() {
        // %XX with non-hex digits should be left alone, not panic.
        assert_eq!(percent_decode("%XY"), "%XY");
    }

    #[test]
    fn passes_through_truncated_escape() {
        assert_eq!(percent_decode("a%"), "a%");
        assert_eq!(percent_decode("a%2"), "a%2");
    }

    #[test]
    fn does_not_panic_on_non_ascii_after_percent() {
        // Previously this panicked at "byte index is not a char boundary"
        // because &str[i+1..i+3] cuts into the middle of "é" (2 bytes in UTF-8).
        let _ = percent_decode("%é");

        // Realistic case: a query value mixing UTF-8 with valid escapes.
        // The legitimate ones still decode.
        assert_eq!(percent_decode("name=ré%C3%A9"), "name=ré\u{00e9}");
    }

    #[test]
    fn case_insensitive_hex() {
        assert_eq!(percent_decode("%2a"), "*");
        assert_eq!(percent_decode("%2A"), "*");
    }
}

/// Stop zWork Desktop Control (the helper in Contents/Helpers) when zWork
/// quits. The backend starts it as its own process so macOS treats it as its
/// own app for permissions, which also means it outlives the backend. The
/// socket path matches `desktop_socket_path` in sidecar-rust/src/cua/mod.rs.
#[cfg(target_os = "macos")]
fn stop_cua_driver_on_quit(_app: &tauri::AppHandle) {
    let Ok(exe) = std::env::current_exe() else { return };
    // zWork.app/Contents/MacOS/zWork -> zWork.app/Contents
    let Some(contents) = exe.parent().and_then(|p| p.parent()) else { return };
    let bin = contents.join("Helpers/CuaDriver.app/Contents/MacOS/cua-driver");
    if !bin.exists() {
        return;
    }
    let socket = std::env::var_os("ZWORK_DESKTOP_SOCKET")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("zwork-desktop-control.sock"));
    if !socket.exists() {
        return;
    }
    let _ = Command::new(bin)
        .arg("stop")
        .arg("--socket")
        .arg(&socket)
        .env("CUA_DRIVER_RS_UPDATE_CHECK", "false")
        .env("CUA_DRIVER_RS_TELEMETRY_ENABLED", "false")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Windows/Linux: the backend runs the driver bundled in resources/binaries,
/// whose daemon likewise outlives the backend being stopped.
#[cfg(not(target_os = "macos"))]
fn stop_cua_driver_on_quit(app: &tauri::AppHandle) {
    let Ok(res) = app.path().resource_dir() else { return };
    let bin = res.join("binaries").join(format!("cua-driver{}", std::env::consts::EXE_SUFFIX));
    if !bin.exists() {
        return;
    }
    let mut c = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _ = c.arg("stop").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// WebKit asks "Allow zWork to use speech recognition?" on every launch unless the
/// webview's UI delegate answers this private callback; wry only answers the mic one.
/// macOS still asks once for the microphone and speech recognition themselves.
#[cfg(target_os = "macos")]
fn allow_speech_recognition(webview: *mut std::ffi::c_void) {
    use block2::Block;
    use objc2::runtime::{AnyObject, Bool, Imp, Sel};
    use objc2::{msg_send, sel};

    extern "C-unwind" fn grant(
        _this: *mut AnyObject,
        _cmd: Sel,
        _webview: *mut AnyObject,
        _origin: *mut AnyObject,
        handler: &Block<dyn Fn(Bool)>,
    ) {
        handler.call((Bool::YES,));
    }

    unsafe {
        let webview = webview as *mut AnyObject;
        if webview.is_null() {
            return;
        }
        let delegate: *mut AnyObject = msg_send![webview, UIDelegate];
        let Some(delegate) = delegate.as_ref() else { return };
        let imp: Imp = std::mem::transmute(
            grant as extern "C-unwind" fn(_, _, _, _, &Block<dyn Fn(Bool)>),
        );
        // Fails harmlessly (returns NO) if the class already has it.
        objc2::ffi::class_addMethod(
            delegate.class() as *const _ as *mut _,
            sel!(_webView:requestSpeechRecognitionPermissionForOrigin:decisionHandler:),
            imp,
            c"v@:@@@?".as_ptr(),
        );
    }
}

/// host-crashes.jsonl rolls over to host-crashes.old.jsonl past this size.
const HOST_CRASH_LOG_CAP: u64 = 1_000_000;
/// Byte limits per field, so one record can't blow the cap by itself.
const HOST_CRASH_BACKTRACE_MAX: usize = 16_000;
const HOST_CRASH_TEXT_MAX: usize = 4_000;

/// The first `max` bytes of `s`, cut back to a char boundary.
fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// One crash record as a JSON line. Only what the panic itself says: no
/// environment variables or launch arguments, which can hold keys.
fn host_crash_line(ts_secs: u64, thread: &str, message: &str, location: &str, backtrace: &str) -> String {
    let record = serde_json::json!({
        "ts": ts_secs.to_string(),
        "kind": "panic",
        "process": "tauri-host",
        "thread": cut(thread, HOST_CRASH_TEXT_MAX),
        "message": cut(message, HOST_CRASH_TEXT_MAX),
        "location": cut(location, HOST_CRASH_TEXT_MAX),
        "backtrace": cut(backtrace, HOST_CRASH_BACKTRACE_MAX),
        "version": env!("CARGO_PKG_VERSION"),
    });
    format!("{record}\n")
}

/// Appends `line`, first moving a file that would pass `cap` to `<name>.old.jsonl`
/// (replacing the previous one), so the log never grows past about 2 × cap on disk.
/// If that move fails (say the old file is locked), the file starts over instead.
fn append_capped(path: &std::path::Path, line: &str, cap: u64) {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let roll = size > 0 && size + line.len() as u64 > cap;
    let start_over = roll && std::fs::rename(path, path.with_extension("old.jsonl")).is_err();
    let mut open = std::fs::OpenOptions::new();
    open.create(true);
    if start_over {
        open.write(true).truncate(true);
    } else {
        open.append(true);
    }
    if let Ok(mut f) = open.open(path) {
        let _ = std::io::Write::write_all(&mut f, line.as_bytes());
    }
}

#[cfg(test)]
mod host_crash_log_tests {
    use super::*;

    #[test]
    fn a_record_carries_message_location_and_version_only() {
        let line = host_crash_line(42, "main", "boom", "src/main.rs:1:2", &"x".repeat(50_000));
        assert!(line.ends_with('\n') && !line[..line.len() - 1].contains('\n'));
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["message"], "boom");
        assert_eq!(v["location"], "src/main.rs:1:2");
        assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(v["backtrace"].as_str().unwrap().len(), HOST_CRASH_BACKTRACE_MAX);
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["backtrace", "kind", "location", "message", "process", "thread", "ts", "version"]);
    }

    #[test]
    fn huge_fields_are_cut_by_bytes_on_a_char_boundary() {
        // 3-byte chars: a char count would let 3x the bytes through.
        let wide = "\u{20AC}".repeat(100_000);
        let line = host_crash_line(1, &wide, &wide, &wide, &wide);
        assert!(line.len() < HOST_CRASH_BACKTRACE_MAX + 3 * HOST_CRASH_TEXT_MAX + 500, "{}", line.len());
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        let msg = v["message"].as_str().unwrap();
        assert!(msg.len() <= HOST_CRASH_TEXT_MAX && msg.len() > HOST_CRASH_TEXT_MAX - 3);
        assert!(v["backtrace"].as_str().unwrap().len() <= HOST_CRASH_BACKTRACE_MAX);
        assert_eq!(cut("ab\u{20AC}", 3), "ab");
    }

    #[test]
    fn a_failed_roll_over_starts_the_file_over() {
        let dir = std::env::temp_dir().join(format!("zwork-host-crash-{}", uuid::Uuid::new_v4().simple()));
        // A non-empty folder where the old file goes makes the rename fail.
        std::fs::create_dir_all(dir.join("host-crashes.old.jsonl").join("x")).unwrap();
        let path = dir.join("host-crashes.jsonl");
        std::fs::write(&path, "a".repeat(990)).unwrap();
        append_capped(&path, "new record\n", 1_000);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new record\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_rolls_over_at_the_cap() {
        let dir = std::env::temp_dir().join(format!("zwork-host-crash-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("host-crashes.jsonl");
        let old = dir.join("host-crashes.old.jsonl");
        let line = format!("{}\n", "a".repeat(99));
        for _ in 0..10 {
            append_capped(&path, &line, 1_000);
        }
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 1_000, "fits exactly");
        assert!(!old.exists());
        append_capped(&path, "new\n", 1_000);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
        assert_eq!(std::fs::metadata(&old).unwrap().len(), 1_000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn main() {
    // Install a panic hook so a crash in the Tauri host process (the GUI
    // itself, not the sidecar) is captured to <data>/host-crashes.jsonl
    // (next to backend.log, capped at about 1 MB; Send logs includes this file,
    // not the rolled-over host-crashes.old.jsonl)
    // instead of vanishing. Chains to the default hook so stderr output is
    // preserved. This is the foundation any future Sentry/minidump sink
    // plugs into. Must run before anything that can panic.
    {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = info.payload();
            let msg = if let Some(s) = payload.downcast_ref::<&'static str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "Box<dyn Any> panic payload".to_string()
            };
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_default();
            let thread = std::thread::current();
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let ts_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let line = host_crash_line(ts_secs, thread.name().unwrap_or("<unnamed>"), &msg, &location, &backtrace);
            let dir = zwork_data_dir();
            let _ = std::fs::create_dir_all(&dir);
            append_capped(&dir.join("host-crashes.jsonl"), &line, HOST_CRASH_LOG_CAP);
            prev(info);
        }));
    }

    configure_linux_webview_env();

    let app = tauri::Builder::default()
        // Must be the first plugin. Closing the window only hides it to the
        // tray, so launching zWork again used to start a second app (and a
        // second backend on the same port) whose window vanished at once;
        // now the relaunch just brings the running window back.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|a| a == AT_LOGIN_ARG) {
                return;
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        // After single-instance: a second launch with a zwork:// link reaches this plugin.
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(process_init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![AT_LOGIN_ARG])))
        .plugin(UpdaterBuilder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app: &tauri::AppHandle, shortcut, event| {
            use tauri_plugin_global_shortcut::ShortcutState;
            if event.state() == ShortcutState::Pressed && pilot_shortcut().as_ref() == Some(shortcut) {
                toggle_pilot(app);
                return;
            }
            let current = overlay_shortcut().lock().unwrap().clone();
            if event.state() == ShortcutState::Pressed && current.as_ref() == Some(&shortcut) {
                // The overlay window is the desktop companion: the shortcut shows it
                // and asks it to open (or close) its chat card.
                if let Some(window) = app.get_webview_window("overlay") {
                    use tauri::Emitter;
                    let _ = window.show();
                    let _ = window.set_focus();
                    let _ = app.emit_to("overlay", "companion-summon", ());
                }
            }
        }).build())
        .invoke_handler(tauri::generate_handler![
            open_external,
            choose_folder,
            save_text_file,
            notify,
            log_event,
            set_app_icon,
            ensure_backend,
            restart_backend,
            begin_desktop_auth,
            open_macos_privacy_pane,
            list_windows_native,
            capture_window_native,
            screen_capture_preflight,
            request_screen_capture,
            register_overlay_shortcut,
            get_overlay_shortcut,
            get_sidecar_token,
            is_store_install,
            get_launch_at_login,
            set_launch_at_login,
            dictation_start,
            dictation_stop,
            take_deep_link,
            set_tray_recording
        ])
        .setup(|app| {
            // shortcut: the window can flash before this hide; start it hidden if anyone notices.
            // Started by login: stay in the tray and just run schedules.
            if std::env::args().any(|a| a == AT_LOGIN_ARG) {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }

            // zwork:// links (group-chat invites). Installers register the scheme;
            // only dev builds and AppImages (which have no installer) register here,
            // so a stray copy never takes the links from the installed app.
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                #[cfg(any(windows, target_os = "linux"))]
                {
                    if cfg!(debug_assertions) || std::env::var_os("APPIMAGE").is_some() {
                        let _ = app.deep_link().register_all();
                    }
                }
                let handle = app.handle().clone();
                app.deep_link().on_open_url(move |e| {
                    open_link(&handle, e.urls().iter().map(|u| u.to_string()).collect())
                });
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    open_link(app.handle(), urls.iter().map(|u| u.to_string()).collect());
                }
            }

            use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

            // Check for user-configured shortcut in localStorage first
            let default_shortcut_str = "Control+Alt+Space".to_string();
            let shortcut: Shortcut = default_shortcut_str.parse().unwrap();
            if let Some(pilot) = pilot_shortcut() {
                if let Err(e) = app.global_shortcut().register(*pilot) {
                    eprintln!("zWork: failed to register quick control shortcut {PILOT_SHORTCUT}: {e}");
                }
            }
            // The pointer only shows where to click; clicks go through it to the app below.
            // Not on Linux: there this ends the app while the window has never been shown
            // (pilotWindow.ts asks for it right after showing it).
            #[cfg(not(target_os = "linux"))]
            if let Some(pointer) = app.get_webview_window("pointer") {
                let _ = pointer.set_ignore_cursor_events(true);
            }

            if COMPANION_ENABLED {
                match app.global_shortcut().register(shortcut) {
                    Ok(_) => {
                        *overlay_shortcut().lock().unwrap() = Some(shortcut);
                        println!("zWork: registered global overlay shortcut: {}", default_shortcut_str);
                    }
                    Err(e) => eprintln!("zWork: failed to register global shortcut {}: {e}", default_shortcut_str),
                }
            }

            // System tray
            let show_item = MenuItemBuilder::with_id("show", "Show zWork").build(app)?;
            let meeting_item = MenuItemBuilder::with_id("meeting", TRAY_RECORD).build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit zWork").build(app)?;
            let menu = MenuBuilder::new(app).items(&[&show_item, &meeting_item, &quit_item]).build()?;
            let _ = TRAY_MEETING.set(meeting_item);

            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("zWork")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    // The window comes up so the recording (or its notes) is in view,
                    // and the page starts or stops it.
                    "meeting" => {
                        use tauri::Emitter;
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.unminimize();
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                        let _ = app.emit_to("main", "tray-meeting", ());
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let is_visible = w.is_visible().unwrap_or(false);
                            if is_visible {
                                let _ = w.hide();
                            } else {
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                        }
                    }
                })
                .build(app)?;

            // Close-to-tray: intercept main window close to hide instead
            if let Some(main_window) = app.get_webview_window("main") {
                // The UI is laid out in 11-13px; start at a reading size like
                // ChatGPT/Claude (~16px body). Cmd +/- still adjusts it.
                let _ = main_window.set_zoom(1.1);
                #[cfg(target_os = "macos")]
                let _ = main_window.with_webview(|wv| allow_speech_recognition(wv.inner()));
                let win = main_window.clone();
                main_window.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = win.hide();
                    }
                    // macOS lays the title bar out again (leaving full screen, another
                    // display, appearance change) and the window buttons fall back to
                    // its default spot, out of line with the header.
                    #[cfg(target_os = "macos")]
                    if matches!(
                        event,
                        WindowEvent::Resized(_)
                            | WindowEvent::Focused(true)
                            | WindowEvent::ScaleFactorChanged { .. }
                            | WindowEvent::ThemeChanged(_)
                    ) {
                        pin_traffic_lights(&win);
                    }
                });
            }

            Ok(())
        })
        .manage(Backend(Mutex::new(BackendState::new())))
        .manage(SidecarToken(uuid::Uuid::new_v4().to_string()))
        .build(tauri::generate_context!())
        .expect("error while building zWork");

    let app_handle = app.handle().clone();
    if let Some(backend) = app_handle.try_state::<Backend>() {
        if let Ok(mut guard) = backend.0.lock() {
            guard.child = spawn_backend_initial(&app_handle);
            if guard.child.is_some() {
                guard.spawned_at = Some(Instant::now());
            }
        }
    }
    start_backend_watchdog(app_handle.clone());

    app.run(|app_handle, event| {
        // Clicking zWork in the Dock or Finder while it runs doesn't start a second copy on macOS;
        // the running one gets Reopen. A login launch starts hidden, so without this the click did nothing.
        // Don't trust has_visible_windows: the companion pill counts as visible while "main" is hidden.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            if let Some(w) = app_handle.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }
        if matches!(event, RunEvent::ExitRequested { .. } | RunEvent::Exit) {
            if let Some(backend) = app_handle.try_state::<Backend>() {
                if let Ok(mut guard) = backend.0.lock() {
                    guard.quitting = true;
                    if let Some(child) = guard.child.take() {
                        save_before_stop(&sidecar_token(app_handle));
                        child.shutdown("zWork is quitting");
                        eprintln!("[zwork] backend stopped");
                    }
                }
            }
            // Stop the CuaDriver daemon so it doesn't keep burning CPU after quit.
            stop_cua_driver_on_quit(app_handle);
        }
    });
}

/// Puts the window buttons back where tauri.conf.json's trafficLightPosition
/// says (the same moves Tauri makes at start-up).
#[cfg(target_os = "macos")]
fn pin_traffic_lights(win: &tauri::WebviewWindow) {
    use objc2::{msg_send, runtime::AnyObject};
    use objc2_foundation::{NSPoint, NSRect};
    const X: f64 = 20.0; // keep in step with trafficLightPosition in tauri.conf.json
    const Y: f64 = 30.0;
    let Ok(ns) = win.ns_window() else { return };
    let w = ns as *mut AnyObject;
    unsafe {
        let buttons: [*mut AnyObject; 3] = [0usize, 1, 2].map(|k| msg_send![w, standardWindowButton: k]);
        if buttons.iter().any(|b| b.is_null()) {
            return;
        }
        let close: NSRect = msg_send![buttons[0], frame];
        let mini: NSRect = msg_send![buttons[1], frame];
        let parent: *mut AnyObject = msg_send![buttons[0], superview];
        let container: *mut AnyObject = if parent.is_null() { parent } else { msg_send![parent, superview] };
        if container.is_null() {
            return;
        }
        let window_frame: NSRect = msg_send![w, frame];
        let mut bar: NSRect = msg_send![container, frame];
        bar.size.height = close.size.height + Y;
        bar.origin.y = window_frame.size.height - bar.size.height;
        let _: () = msg_send![container, setFrame: bar];
        let gap = mini.origin.x - close.origin.x;
        for (i, b) in buttons.iter().enumerate() {
            let f: NSRect = msg_send![*b, frame];
            let _: () = msg_send![*b, setFrameOrigin: NSPoint::new(X + i as f64 * gap, f.origin.y)];
        }
    }
}
