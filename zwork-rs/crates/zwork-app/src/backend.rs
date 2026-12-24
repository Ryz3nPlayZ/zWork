//! Local backend (`rwork-backend`) supervisor.
//!
//! Replaces the Tauri shell's sidecar management: mints the per-run token,
//! spawns the sidecar on 127.0.0.1:8797, pipes its output to `backend.log`,
//! respawns with backoff after unexpected exits, and kills the process tree
//! (including connector children) on shutdown.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, Mutex};

/// The native app is a test build that lives next to the shipped zWork, so it
/// has its own name, port and data folder. The shipped app owns port 8787 and
/// the "zWork" folder. Change these three when this app replaces it.
pub const APP_NAME: &str = "zWork Test";
#[cfg(target_os = "windows")]
pub const APP_ID: &str = "com.zwork.desktop.test";
pub const DEFAULT_PORT: u16 = 8797;
const SHIPPED_PORT: u16 = 8787;
const SHIPPED_DATA_DIR: &str = "zWork";
pub const HOST: &str = "127.0.0.1";

/// Backoff before respawning a backend that exited on its own.
const RESPAWN_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];
/// After that it keeps trying, but only this often.
const RESPAWN_SLOW: Duration = Duration::from_secs(60);
/// A backend that ran at least this long resets the crash backoff.
const RESPAWN_RESET_AFTER: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Healthy,
    Down,
    /// Connected but no reply in time: busy, don't kill.
    Busy,
}

enum Cmd {
    Restart,
    /// The sender is dropped once the backend has stopped.
    Shutdown(#[allow(dead_code)] oneshot::Sender<()>),
}

pub struct BackendPaths {
    pub data_dir: PathBuf,
    pub home_dir: PathBuf,
    pub workspace: PathBuf,
    pub log_file: PathBuf,
}

impl BackendPaths {
    pub fn resolve() -> Self {
        let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
        let data_dir = own_dir(std::env::var_os("ZWORK_APP_HOME"), &base)
            .unwrap_or_else(|| base.join(APP_NAME));
        let home_dir = own_dir(std::env::var_os("ZWORK_HOME"), &base)
            .unwrap_or_else(|| data_dir.join("state"));
        let workspace = home_dir.join("workspace");
        std::fs::create_dir_all(&workspace).ok();
        let log_file = data_dir.join("backend.log");
        BackendPaths { data_dir, home_dir, workspace, log_file }
    }
}

/// A folder set in the environment, unless it is the shipped app's: programs
/// the shipped zWork starts inherit its `ZWORK_HOME`.
fn own_dir(value: Option<OsString>, base: &Path) -> Option<PathBuf> {
    let dir = PathBuf::from(value.filter(|v| !v.is_empty())?);
    (!dir.starts_with(base.join(SHIPPED_DATA_DIR))).then_some(dir)
}

/// `ZWORK_PORT`, or our own port when it is unset, unreadable or the shipped app's.
fn own_port(value: Option<String>) -> u16 {
    value.and_then(|v| v.parse().ok()).filter(|p| *p != SHIPPED_PORT).unwrap_or(DEFAULT_PORT)
}

struct Inner {
    token: String,
    paths: BackendPaths,
    port: u16,
    quitting: AtomicBool,
    pid: AtomicU32,
    crashed: AtomicBool,
    cmd_tx: Mutex<Option<mpsc::UnboundedSender<Cmd>>>,
}

#[derive(Clone)]
pub struct Backend {
    inner: Arc<Inner>,
}

impl Backend {
    /// Creates the manager and starts the supervisor loop on the current tokio runtime.
    /// Port comes from `ZWORK_PORT` when set (tests and QA use 8799 so they
    /// never touch the owner's running app on 8787).
    pub fn start() -> Self {
        Self::start_on_port(own_port(std::env::var("ZWORK_PORT").ok()))
    }

    pub fn start_on_port(port: u16) -> Self {
        let paths = BackendPaths::resolve();
        let token = std::env::var("ZWORK_SIDECAR_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().hyphenated().to_string());
        let inner = Arc::new(Inner {
            token,
            paths,
            port,
            quitting: AtomicBool::new(false),
            pid: AtomicU32::new(0),
            crashed: AtomicBool::new(false),
            cmd_tx: Mutex::new(None),
        });
        let backend = Backend { inner };
        let sup = backend.clone();
        tokio::spawn(async move {
            let (tx, rx) = mpsc::unbounded_channel();
            *sup.inner.cmd_tx.lock().await = Some(tx);
            supervise(sup, rx).await;
        });
        backend
    }

    pub fn token(&self) -> &str {
        &self.inner.token
    }

    pub fn port(&self) -> u16 {
        self.inner.port
    }

    pub fn base_url(&self) -> String {
        format!("http://{}:{}", HOST, self.inner.port)
    }

    pub fn paths(&self) -> &BackendPaths {
        &self.inner.paths
    }

    pub fn pid(&self) -> Option<u32> {
        let pid = self.inner.pid.load(Ordering::Relaxed);
        (pid != 0).then_some(pid)
    }

    pub fn crashed(&self) -> bool {
        self.inner.crashed.load(Ordering::Relaxed)
    }

    pub async fn health(&self) -> Health {
        probe_health(HOST, self.inner.port, &self.inner.token, Duration::from_secs(5)).await
    }

    /// Restarts the backend if it is down and waits until it answers (at most 15 seconds).
    pub async fn ensure(&self) {
        if self.health().await != Health::Down {
            return;
        }
        self.restart().await;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.health().await != Health::Down {
                return;
            }
        }
    }

    /// Reports when the backend goes away and when it is back, for as long as the app runs.
    pub async fn watch(self, tx: async_channel::Sender<crate::app::AppEvent>) {
        let (mut up, mut misses) = (true, 0);
        loop {
            // Two misses in a row: a quick restart isn't worth a banner.
            tokio::time::sleep(Duration::from_secs(if up && misses == 0 { 5 } else { 2 })).await;
            misses = if self.health().await == Health::Down { misses + 1 } else { 0 };
            if up != (misses < 2) {
                up = misses < 2;
                if tx.send(crate::app::AppEvent::BackendUp(up)).await.is_err() {
                    return;
                }
            }
        }
    }

    /// Asks the supervisor to kill and respawn the backend.
    pub async fn restart(&self) {
        self.inner.crashed.store(false, Ordering::Relaxed);
        if let Some(tx) = self.inner.cmd_tx.lock().await.as_ref() {
            let _ = tx.send(Cmd::Restart);
        }
    }

    /// Saves live replies, kills the backend tree, stops respawns and waits
    /// (at most 4 seconds) until that is done.
    pub async fn shutdown(&self) {
        self.inner.quitting.store(true, Ordering::Relaxed);
        let (done, stopped) = oneshot::channel();
        if let Some(tx) = self.inner.cmd_tx.lock().await.as_ref() {
            let _ = tx.send(Cmd::Shutdown(done));
        }
        let _ = tokio::time::timeout(Duration::from_secs(4), stopped).await;
    }
}

fn respawn_delay(quick_crashes: u32) -> Duration {
    RESPAWN_DELAYS.get(quick_crashes as usize).copied().unwrap_or(RESPAWN_SLOW)
}

async fn supervise(backend: Backend, mut rx: mpsc::UnboundedReceiver<Cmd>) {
    // A previous app instance may have left its sidecar running on our port
    // (e.g. the app was force-closed).
    end_leftover(backend.paths()).await;
    let mut quick_crashes: u32 = 0;
    loop {
        if backend.inner.quitting.load(Ordering::Relaxed) {
            break;
        }
        let child = match spawn_child(&backend).await {
            Ok(c) => c,
            Err(e) => {
                log_line(&backend, &format!("sidecar spawn failed: {e}"));
                backend.inner.crashed.store(true, Ordering::Relaxed);
                if !sleep_or_cmd(&mut rx, Duration::from_secs(2)).await {
                    break;
                }
                continue;
            }
        };
        let started = Instant::now();
        backend.inner.pid.store(child.id().unwrap_or(0), Ordering::Relaxed);
        backend.inner.crashed.store(false, Ordering::Relaxed);
        let mut child = child;

        enum Exit {
            Exited(std::io::Result<std::process::ExitStatus>),
            Cmd(Option<Cmd>),
        }
        let exit = tokio::select! {
            status = child.wait() => Exit::Exited(status),
            cmd = rx.recv() => Exit::Cmd(cmd),
        };
        backend.inner.pid.store(0, Ordering::Relaxed);

        match exit {
            Exit::Cmd(done @ (Some(Cmd::Shutdown(_)) | None)) => {
                save_live_replies(&backend.base_url(), &backend.token()).await;
                kill_tree(&mut child).await;
                let _ = backend.inner.quitting.swap(true, Ordering::Relaxed);
                drop(done);
                break;
            }
            Exit::Cmd(Some(Cmd::Restart)) => {
                kill_tree(&mut child).await;
                log_line(&backend, "backend restart requested");
                quick_crashes = 0;
                // Let the port clear before the next spawn.
                tokio::time::sleep(Duration::from_millis(150)).await;
                continue;
            }
            Exit::Exited(status) => {
                let lived = started.elapsed();
                log_line(&backend, &format!("backend exited: {status:?} after {lived:?}"));
                if backend.inner.quitting.load(Ordering::Relaxed) {
                    break;
                }
                backend.inner.crashed.store(true, Ordering::Relaxed);
                if lived >= RESPAWN_RESET_AFTER {
                    quick_crashes = 0;
                }
                let delay = respawn_delay(quick_crashes);
                quick_crashes += 1;
                log_line(&backend, &format!("respawn in {delay:?}"));
                if !sleep_or_cmd(&mut rx, delay).await {
                    break;
                }
            }
        }
    }
    backend.inner.pid.store(0, Ordering::Relaxed);
}

/// Ends a backend that an earlier zWork started and left behind (a force quit),
/// which would keep our port and data folder. Any other backend is left alone.
async fn end_leftover(paths: &BackendPaths) {
    // The backend holds this lock while it runs (`paths::lock_data_folder` there).
    let running = std::fs::File::open(paths.home_dir.join("backend.lock"))
        .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
    let pid = std::fs::read_to_string(pid_file(paths)).ok().and_then(|p| p.trim().parse::<u32>().ok());
    let (true, Some(pid)) = (running, pid) else { return };
    let pid = pid.to_string();
    #[cfg(windows)]
    {
        let list = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .creation_flags(0x0800_0000)
            .output()
            .await;
        if list.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("rwork-backend")) {
            let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &pid]).creation_flags(0x0800_0000).status().await;
        }
    }
    #[cfg(not(windows))]
    {
        let name = Command::new("ps").args(["-p", &pid, "-o", "comm="]).stdin(Stdio::null()).output().await;
        if name.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("rwork-backend")) {
            let _ = Command::new("kill").args(["-9", &pid]).stdin(Stdio::null()).status().await;
        }
    }
    // Let the port and the folder clear.
    tokio::time::sleep(Duration::from_millis(300)).await;
}

/// Which backend this app started last.
fn pid_file(paths: &BackendPaths) -> PathBuf {
    paths.data_dir.join("backend.pid")
}

/// Sleeps for `delay`, returning false if shutdown was requested meanwhile.
async fn sleep_or_cmd(rx: &mut mpsc::UnboundedReceiver<Cmd>, delay: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + delay;
    tokio::select! {
        _ = tokio::time::sleep_until(deadline) => true,
        cmd = rx.recv() => match cmd {
            Some(Cmd::Shutdown(_)) | None => false,
            Some(Cmd::Restart) => true,
        }
    }
}

/// Finds the `rwork-backend` executable.
pub fn resolve_backend_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ZWORK_BACKEND_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let exe_name = if cfg!(windows) { "rwork-backend.exe" } else { "rwork-backend" };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(exe_name));
            candidates.push(dir.join("zwork-backend.exe"));
            candidates.push(dir.join("zwork-backend"));
            // Running from `target/debug` or `target/release` in the workspace.
            candidates.push(dir.join("rwork-backend.exe"));
        }
    }
    // Dev fallback: the workspace target dir shared by both crates.
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for profile in ["debug", "release"] {
        candidates.push(manifest.join("../../.cargo-target").join(profile).join(exe_name));
        candidates.push(manifest.join("../../target").join(profile).join(exe_name));
    }
    candidates.into_iter().find(|p| p.is_file())
}

async fn spawn_child(backend: &Backend) -> Result<Child, String> {
    let bin = resolve_backend_bin().ok_or_else(|| {
        "rwork-backend binary not found. Build it with `cargo build -p rwork-backend` or set ZWORK_BACKEND_BIN."
            .to_string()
    })?;
    let paths = &backend.inner.paths;
    std::fs::create_dir_all(&paths.workspace).map_err(|e| e.to_string())?;
    log_line(backend, &format!("spawning {} on port {}", bin.display(), backend.inner.port));

    let mut cmd = Command::new(&bin);
    cmd.current_dir(&paths.workspace)
        .env("ZWORK_HOME", &paths.home_dir)
        .env("ZWORK_HOST", HOST)
        .env("ZWORK_PORT", backend.inner.port.to_string())
        .env("ZWORK_SIDECAR_TOKEN", &backend.inner.token)
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(false);
    // Skills ship with the app: Contents/Resources on macOS, Resources next to the exe on Windows.
    if let Some(res) = bin.parent().and_then(|dir| {
        [dir.join("../Resources"), dir.join("Resources")].into_iter().find(|r| r.is_dir())
    }) {
        cmd.env("ZWORK_RESOURCES", res);
    }
    // The desktop-control helper's default socket belongs to the shipped app.
    cmd.env("ZWORK_DESKTOP_SOCKET", std::env::temp_dir().join("zwork-test-desktop-control.sock"));
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: don't flash a console window for the backend.
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
    if let Some(pid) = child.id() {
        let _ = std::fs::write(pid_file(paths), pid.to_string());
    }
    if let Some(stdout) = child.stdout.take() {
        pipe_log(stdout, paths.log_file.clone());
    }
    if let Some(stderr) = child.stderr.take() {
        pipe_log(stderr, paths.log_file.clone());
    }
    Ok(child)
}

fn pipe_log<R>(reader: R, log_file: PathBuf)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(mut f) = tokio::fs::OpenOptions::new().create(true).append(true).open(&log_file).await {
                let _ = f.write_all(line.as_bytes()).await;
                let _ = f.write_all(b"\n").await;
            }
        }
    });
}

pub fn log_line(backend: &Backend, msg: &str) {
    append_log(&backend.inner.paths.log_file, msg);
}

pub fn append_log(log_file: &Path, msg: &str) {
    if let Some(dir) = log_file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_file) {
        use std::io::Write;
        // One write, so a backend line written at the same moment can't split it.
        let _ = f.write_all(format!("[{}] {}\n", timestamp(), msg).as_bytes());
    }
}

/// When the app started; `main` touches it first.
pub static STARTED: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

/// How far the start has come, in backend.log. The package check waits for
/// "[start] Login shown" and "[start] Main shown" (scripts/smoke-package.py).
pub fn log_start(backend: &Backend, step: &str) {
    log_line(backend, &format!("[start] {step} after {} ms", STARTED.elapsed().as_millis()));
}

fn timestamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

async fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let out = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status()
            .await;
        if let Err(e) = out {
            log_line_simple(&format!("taskkill failed for pid {pid}: {e}"));
        }
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

fn log_line_simple(msg: &str) {
    // Best-effort fallback when no Backend handle is around.
    let _ = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("zwork-app.log")).and_then(|mut f| {
        use std::io::Write;
        writeln!(f, "[{}] {}", timestamp(), msg)
    });
}

/// Mirrors the Tauri host's raw TCP health probe so we never allocate a full
/// HTTP client for a liveness check.
pub async fn probe_health(host: &str, port: u16, token: &str, timeout: Duration) -> Health {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let connect = tokio::time::timeout(
        timeout,
        tokio::net::TcpStream::connect((host, port)),
    )
    .await;
    let mut stream = match connect {
        Ok(Ok(s)) => s,
        _ => return Health::Down,
    };
    let req = format!(
        "GET /api/health HTTP/1.0\r\nHost: {host}\r\nx-zwork-token: {token}\r\n\r\n"
    );
    if let Err(e) = stream.write_all(req.as_bytes()).await {
        return if e.kind() == std::io::ErrorKind::TimedOut { Health::Busy } else { Health::Down };
    }
    let mut buf = [0u8; 256];
    match tokio::time::timeout(timeout, stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => {
            let head = String::from_utf8_lossy(&buf[..n]);
            if head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200") {
                Health::Healthy
            } else {
                Health::Down
            }
        }
        Ok(Ok(_)) => Health::Down,
        Ok(Err(_)) => Health::Down,
        Err(_) => Health::Busy,
    }
}

/// Asks the backend to persist in-flight live replies before shutdown.
pub async fn save_live_replies(base_url: &str, token: &str) {
    let client = match crate::api::local_client().timeout(Duration::from_secs(2)).build() {
        Ok(c) => c,
        Err(_) => return,
    };
    let _ = client
        .post(format!("{base_url}/api/live-replies/save"))
        .header("x-zwork-token", token)
        .send()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respawn_backoff_wraps_reasonable_values() {
        assert_eq!(RESPAWN_DELAYS.len(), 3);
        assert!(RESPAWN_RESET_AFTER > RESPAWN_DELAYS[2]);
    }

    #[test]
    fn a_backend_that_keeps_crashing_is_still_tried_again() {
        assert_eq!(respawn_delay(0), Duration::from_secs(1));
        assert_eq!(respawn_delay(3), RESPAWN_SLOW);
        assert_eq!(respawn_delay(500), RESPAWN_SLOW);
    }

    /// Not a check: what the next test starts and ends.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn stand_in_backend() {
        std::thread::sleep(Duration::from_secs(60));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn only_a_backend_an_earlier_zwork_left_behind_is_ended() {
        let dir = std::env::temp_dir().join(format!("zwork-left-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = BackendPaths { data_dir: dir.clone(), home_dir: dir.clone(), workspace: dir.clone(), log_file: dir.join("log") };
        // Stands in for a backend: `ps` shows its file name. This test program itself, because a
        // copy of a system one may end at once (`sleep` is part of a bigger program on new Ubuntus).
        let exe = dir.join("rwork-backend");
        let me = std::env::current_exe().unwrap();
        std::fs::hard_link(&me, &exe).or_else(|_| std::fs::copy(&me, &exe).map(|_| ())).unwrap();
        let start = || {
            std::process::Command::new(&exe)
                .args(["--ignored", "--exact", "backend::tests::stand_in_backend"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        };
        let (mut ours, mut other) = (start(), start());
        std::fs::write(pid_file(&paths), ours.id().to_string()).unwrap();

        // Nothing holds the folder: the number is an old one, whoever has it now.
        std::fs::write(dir.join("backend.lock"), "").unwrap();
        end_leftover(&paths).await;
        std::thread::sleep(Duration::from_millis(300)); // long enough to notice a stand-in that ends by itself
        assert!(ours.try_wait().unwrap().is_none() && other.try_wait().unwrap().is_none());

        let lock = std::fs::File::open(dir.join("backend.lock")).unwrap();
        lock.try_lock().unwrap();
        end_leftover(&paths).await;
        assert!(ours.try_wait().unwrap().is_some());
        assert!(other.try_wait().unwrap().is_none(), "one we didn't start keeps running");
        let _ = other.kill();
        let _ = other.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn never_uses_the_shipped_apps_port_or_folder() {
        let base = Path::new("/data");
        assert_ne!(DEFAULT_PORT, SHIPPED_PORT);
        assert_eq!(own_port(None), DEFAULT_PORT);
        assert_eq!(own_port(Some("8787".into())), DEFAULT_PORT);
        assert_eq!(own_port(Some("8799".into())), 8799);
        assert_eq!(own_dir(Some("/data/zWork/state".into()), base), None);
        assert_eq!(own_dir(Some("/data/zWork".into()), base), None);
        assert_eq!(own_dir(None, base), None);
        // Our own folder's name starts the same way, but it is a different folder.
        let ours = base.join(APP_NAME).join("state");
        assert_eq!(own_dir(Some(ours.clone().into()), base), Some(ours));
    }
}
