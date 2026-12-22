use std::path::{Path, PathBuf};
use std::env;

/// ZWORK_HOME is process-global and tests run in parallel: any test that sets it,
/// or needs it to stay put, holds this.
#[cfg(test)]
pub static HOME_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn home_dir() -> PathBuf {
    let p = if let Ok(val) = env::var("ZWORK_HOME") {
        PathBuf::from(val)
    } else {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".zwork")
    };
    let _ = std::fs::create_dir_all(&p);
    p
}

/// Keeps a second backend off this data folder. Hold on to the file: the system
/// frees the lock when this program ends, however it ends.
pub fn lock_data_folder() -> Result<Option<std::fs::File>, String> {
    let path = home_dir().join("backend.lock");
    // Without emptying it: Windows may refuse that while another backend holds the lock.
    let lock = std::fs::File::options().write(true).create(true).truncate(false).open(&path).map_err(std::fs::TryLockError::Error).and_then(|f| f.try_lock().map(|()| f));
    match lock {
        Ok(file) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(format!("another zWork is already using {}", home_dir().display())),
        // A folder that can't lock files (some network drives) must still work.
        Err(std::fs::TryLockError::Error(err)) => {
            tracing::warn!("no lock on {}: {err}", path.display());
            Ok(None)
        }
    }
}

pub fn settings_path() -> PathBuf {
    home_dir().join("settings.json")
}

pub fn chats_dir() -> PathBuf {
    let d = home_dir().join("chats");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[allow(dead_code)]
pub fn runs_dir() -> PathBuf {
    let d = home_dir().join("runs");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn onboarding_path() -> PathBuf {
    home_dir().join("onboarding.json")
}

pub fn repo_root() -> PathBuf {
    if let Ok(val) = env::var("ZWORK_ROOT") {
        let p = PathBuf::from(val);
        if p.exists() {
            return p;
        }
    }
    // Default to current working directory
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn zwork_md_path() -> PathBuf {
    if let Ok(val) = env::var("ZWORK_MD") {
        return PathBuf::from(val);
    }
    let rr = repo_root().join("zwork.md");
    if rr.exists() {
        rr
    } else {
        home_dir().join("zwork.md")
    }
}

pub fn memory_path() -> PathBuf {
    home_dir().join("memory.md")
}

pub fn memories_dir() -> PathBuf {
    let d = home_dir().join("memories");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn user_md_path() -> PathBuf {
    memories_dir().join("USER.md")
}

pub fn memory_md_path() -> PathBuf {
    memories_dir().join("MEMORY.md")
}

#[allow(dead_code)]
pub fn timeline_md_path() -> PathBuf {
    memories_dir().join("TIMELINE.md")
}

pub fn workspace_root() -> PathBuf {
    let d = home_dir().join("workspace");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn workspace_apps_dir() -> PathBuf {
    let d = workspace_root().join("apps");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn workspace_outputs_dir() -> PathBuf {
    let d = workspace_root().join("outputs");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn workspace_uploads_dir() -> PathBuf {
    let d = workspace_root().join("uploads");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn workspace_scratch_dir() -> PathBuf {
    let d = workspace_root().join("scratch");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn projects_dir() -> PathBuf {
    let d = home_dir().join("projects");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn project_dir(project_id: &str) -> PathBuf {
    let d = projects_dir().join(project_id);
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Resolve the skills directory across dev and packaged layouts.
///
/// The repo ships `zWork-Skills/` at its root, but the packaged app has no
/// repo — skills are bundled as a Tauri resource under `Resources/`. We probe,
/// in priority order:
///   1. `ZWORK_ROOT/zWork-Skills`        — explicit dev/custom override
///   2. `ZWORK_RESOURCES/zWork-Skills`   — set by the Tauri app to its
///                                         `resource_dir()` (canonical, cross-platform)
///   3. `<exe>/../Resources/zWork-Skills` — macOS `.app` bundle
///                                            (Contents/MacOS/exe → Contents/Resources)
///   4. `<exe>/Resources/zWork-Skills`    — flat resource layouts
///   5. `repo_root()/zWork-Skills`        — dev fallback (cwd / ZWORK_ROOT)
///
/// Returning a non-existent path is fine: `list_skills()` treats a missing dir
/// as "no skills" rather than erroring.
pub fn skills_dir() -> PathBuf {
    // 1. Explicit override.
    if let Ok(root) = env::var("ZWORK_ROOT") {
        let p = PathBuf::from(root).join("zWork-Skills");
        if p.exists() {
            return p;
        }
    }

    // 2. Tauri resource_dir() passed by the host app.
    if let Ok(res) = env::var("ZWORK_RESOURCES") {
        let p = PathBuf::from(res).join("zWork-Skills");
        if p.exists() {
            return p;
        }
    }

    // 3/4. Derive from our own executable (packaged layouts).
    if let Ok(exe) = env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            // macOS .app: Contents/MacOS/<exe> -> Contents/Resources
            if let Some(contents) = exe_dir.parent() {
                let p = contents.join("Resources").join("zWork-Skills");
                if p.exists() {
                    return p;
                }
            }
            // Flat layout: resources live next to the binary.
            let p = exe_dir.join("Resources").join("zWork-Skills");
            if p.exists() {
                return p;
            }
        }
    }

    // 5. Dev fallback: the checkout this binary was built from, then cwd.
    let built_from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../zWork-Skills");
    if built_from.exists() {
        return built_from;
    }
    repo_root().join("zWork-Skills")
}

pub fn tasks_path() -> PathBuf {
    home_dir().join("tasks.json")
}

pub fn schedules_path() -> PathBuf {
    home_dir().join("schedules.json")
}

pub fn inbox_path() -> PathBuf {
    home_dir().join("inbox.json")
}

/// Per-task aggregated memory. Each scheduled task keeps its own notes file so
/// that, e.g., the invoice-monitor task doesn't pollute the calendar task's
/// context. Mirrors the USER.md / MEMORY.md markdown idiom but scoped per task.
pub fn task_memory_path(task_id: &str) -> PathBuf {
    // Task ids are uuid-v4 simple (hex); validate defensively so a crafted id
    // can't escape the memories dir via path traversal.
    let safe = is_safe_id(task_id);
    let name = if safe {
        format!("task_{}.md", task_id)
    } else {
        "task_invalid.md".to_string()
    };
    memories_dir().join(name)
}

pub fn activity_log_path() -> PathBuf {
    home_dir().join("state").join("activity_log.json")
}

pub fn telemetry_log_path() -> PathBuf {
    home_dir().join("telemetry.jsonl")
}

pub fn agent_log_path() -> PathBuf {
    let d = home_dir().join("logs");
    let _ = std::fs::create_dir_all(&d);
    d.join("agent.jsonl")
}

pub fn is_safe_id(id_str: &str) -> bool {
    if id_str.is_empty() {
        return false;
    }
    id_str.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Give the process the user's real `PATH`, plus zWork's managed runtime
/// (see [`crate::runtime`]).
///
/// An app launched from Finder or the Dock inherits launchd's minimal
/// `/usr/bin:/bin:/usr/sbin:/sbin`, so `npx`/`uvx` MCP servers and the CLIs
/// the agent runs through `bash` (node, python3, brew tools, gh, …) would
/// not be found. Ask the login shell for its `PATH` (bounded by a timeout,
/// since shell rc files can hang) and add the usual install locations.
/// Must run before any threads read the environment.
pub fn hydrate_path() {
    if cfg!(windows) {
        // Windows apps inherit the user's full PATH; only add the runtime.
        let (ahead, behind) = crate::runtime::path_dirs();
        let current = env::var_os("PATH").unwrap_or_default();
        let dirs: Vec<PathBuf> = ahead.into_iter().chain(env::split_paths(&current)).chain(behind).collect();
        if let Ok(merged) = env::join_paths(dirs) {
            // SAFETY: as below — called before any worker threads exist.
            unsafe { env::set_var("PATH", merged) };
        }
        for (key, value) in crate::runtime::process_env() {
            if env::var_os(key).is_none() {
                unsafe { env::set_var(key, value) };
            }
        }
        return;
    }
    let current = env::var("PATH").unwrap_or_default();
    // Launched from a terminal the PATH is already the user's; only the
    // launchd default needs the (slow-ish) login-shell round trip.
    let minimal = current.split(':').all(|d| matches!(d, "" | "/usr/bin" | "/bin" | "/usr/sbin" | "/sbin"));
    let shell_path = if minimal { login_shell_path() } else { None };
    let (ahead, behind) = crate::runtime::path_dirs();
    let as_strings = |v: Vec<PathBuf>| v.into_iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>();
    let mut dirs: Vec<String> = as_strings(ahead);
    dirs.extend(shell_path.map(|p| p.split(':').map(str::to_string).collect::<Vec<_>>()).unwrap_or_default());
    dirs.extend(current.split(':').map(str::to_string));
    if let Some(home) = dirs::home_dir() {
        for rel in [".local/bin", ".cargo/bin", ".bun/bin", ".volta/bin", ".deno/bin", "go/bin"] {
            dirs.push(home.join(rel).to_string_lossy().into_owned());
        }
    }
    dirs.extend(["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(String::from));
    dirs.extend(as_strings(behind));

    let mut seen = std::collections::HashSet::new();
    let merged: Vec<String> = dirs.into_iter().filter(|d| !d.is_empty() && seen.insert(d.clone())).collect();
    let merged = merged.join(":");
    // SAFETY: called at the top of `main`, before the runtime spawns worker
    // threads that could read the environment concurrently.
    if merged != current {
        unsafe { env::set_var("PATH", merged) };
    }
    for (key, value) in crate::runtime::process_env() {
        if env::var_os(key).is_none() {
            unsafe { env::set_var(key, value) };
        }
    }
}

fn login_shell_path() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const MARKER: &str = "__ZWORK_PATH__";
    let shell = env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    // fish keeps PATH as a list (quoted, it joins with spaces).
    let (flags, script) = if shell.ends_with("fish") {
        ("-lc", format!("printf '{MARKER}%s{MARKER}' (string join : $PATH)"))
    } else {
        ("-ilc", format!("printf '{MARKER}%s{MARKER}' \"$PATH\""))
    };
    let mut child = Command::new(&shell)
        .arg(flags)
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    let path = out.split(MARKER).nth(1)?.trim().to_string();
    (!path.is_empty()).then_some(path)
}

/// A Finder-launched app inherits `/` as its working directory, which would
/// make the agent's shell, relative paths and AGENTS.md lookup start at the
/// filesystem root. Work from the zWork workspace instead; a real directory
/// (a terminal launch, a benchmark checkout) is left alone.
pub fn settle_cwd() {
    let at_root = env::current_dir().map_or(true, |d| d.parent().is_none());
    if at_root {
        let _ = env::set_current_dir(workspace_root());
    }
}

pub fn crew_path() -> PathBuf {
    home_dir().join("crew.json")
}

/// Write `contents` to `path` through a temp file and a rename, so a reader
/// never sees half a file. The temp name is unique per call: two saves of the
/// same chat at once must not write into one temp file. On Windows the rename
/// fails while antivirus or the search indexer briefly holds the target open,
/// so it is retried for a moment instead of dropping the save.
pub fn replace_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    replace_file_inner(path, contents, false)
}

/// `replace_file` for files only the user may read (keys, settings): on Unix
/// the temp file is created 0600, so the contents are never readable by others.
pub fn replace_private_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    replace_file_inner(path, contents, true)
}

fn replace_file_inner(path: &Path, contents: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}.{n}.tmp", std::process::id()));
    let mut f = create_new_file(&tmp, private)?;
    // On disk before the rename, so a power cut can't leave an empty file in its place.
    if let Err(e) = f.write_all(contents).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    drop(f);
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            // 5 access denied, 32 sharing violation, 33 lock violation.
            Err(e) if cfg!(windows) && tries < 10 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
}

/// Create `path`, failing if anything is already there. A private file is
/// made 0600 when it's created (and again on the handle, in case the umask or
/// filesystem differs), before a single byte is written.
fn create_new_file(path: &Path, private: bool) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let f = opts.open(path)?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = f.set_permissions(std::fs::Permissions::from_mode(0o600)) {
            drop(f);
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
    }
    #[cfg(not(unix))]
    let _ = private;
    Ok(f)
}

/// Parse a JSON file that the app rewrites on every save (settings, keys).
/// - Missing: the default.
/// - There but won't parse (cut off mid-write, bad UTF-8, wrong shape): a copy
///   is kept as `<name>.unreadable-<hash of its bytes>`, then the default.
///   The same damaged file read again keeps no second copy.
/// - Can't be read at all (locked, no permission), or the copy can't be made:
///   an error. The caller must not save over the file then: it would replace
///   the user's data with defaults.
pub fn read_json_or_set_aside<T: serde::de::DeserializeOwned + Default>(path: &Path) -> std::io::Result<T> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => Ok(v),
        Err(e) => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let why = unreadable_reason(&e);
            match keep_aside(path, &name, &bytes) {
                Ok(aside) => {
                    tracing::warn!("{name} could not be read ({why}); kept a copy as {}", aside.display());
                    Ok(T::default())
                }
                Err(ce) => {
                    tracing::warn!("{name} could not be read ({why}) and no copy could be kept ({ce}); leaving it as is");
                    Err(ce)
                }
            }
        }
    }
}

/// Where a parse failed, without serde's message: that quotes the bad value,
/// which can be an API key, and backend.log goes out with "Send logs".
fn unreadable_reason(e: &serde_json::Error) -> String {
    format!("{:?} error at line {} column {}", e.classify(), e.line(), e.column())
}

/// Copy a damaged file next to itself, named after a hash of its bytes.
/// Copied, not renamed: if this fails the original is still in place, and the
/// caller refuses to save over it. One copy per distinct content, however
/// often the file is read (settings and keys are read on most requests).
fn keep_aside(path: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(bytes).iter().take(8).map(|b| format!("{b:02x}")).collect();
    let aside = path.with_file_name(format!("{name}.unreadable-{hash}"));
    // Kept by an earlier read. Anything else under this name (a copy from an
    // older build cut short by a crash) is rewritten, through temp+rename so
    // no reader ever sees half a copy.
    if std::fs::read(&aside).is_ok_and(|kept| kept == bytes) {
        return Ok(aside);
    }
    replace_private_file(&aside, bytes)?;
    Ok(aside)
}

#[cfg(test)]
mod read_json_tests {
    use super::*;

    #[test]
    fn the_logged_reason_never_quotes_the_bad_value() {
        #[derive(serde::Deserialize, Default)]
        #[allow(dead_code)]
        struct Keys { api_keys: std::collections::HashMap<String, String> }
        let e = serde_json::from_str::<Keys>(r#"{"api_keys":"sk-ant-secret-123"}"#).err().unwrap();
        assert!(e.to_string().contains("sk-ant-secret-123")); // serde's own message would leak it
        let why = unreadable_reason(&e);
        assert!(!why.contains("sk-ant"), "{why}");
        assert!(why.contains("line 1"), "{why}");
    }

    #[test]
    fn one_copy_per_damaged_content() {
        let dir = std::env::temp_dir().join(format!("zwork-aside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secrets.json");
        for bad in [&b"{\"a\":"[..], &b"\xff\xfe not utf-8"[..]] {
            std::fs::write(&path, bad).unwrap();
            // Read many times, as the app does: still one copy per content.
            for _ in 0..5 {
                let v: std::collections::HashMap<String, String> = read_json_or_set_aside(&path).unwrap();
                assert!(v.is_empty());
            }
        }
        let mut kept: Vec<Vec<u8>> = std::fs::read_dir(&dir).unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains(".unreadable-"))
            .map(|p| std::fs::read(p).unwrap())
            .collect();
        kept.sort();
        assert_eq!(kept, vec![b"{\"a\":".to_vec(), b"\xff\xfe not utf-8".to_vec()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cut_short_copy_is_rewritten_not_a_dead_end() {
        let dir = std::env::temp_dir().join(format!("zwork-aside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let bad = b"{\"default_model\":\"x\",";
        std::fs::write(&path, bad).unwrap();
        // First load makes the copy; then a crash leaves only half of it.
        let _: std::collections::HashMap<String, String> = read_json_or_set_aside(&path).unwrap();
        let aside = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains(".unreadable-")).unwrap();
        std::fs::write(&aside, &bad[..5]).unwrap();
        // Later loads still start on defaults and repair the copy.
        let v: std::collections::HashMap<String, String> = read_json_or_set_aside(&path).unwrap();
        assert!(v.is_empty());
        assert_eq!(std::fs::read(&aside).unwrap(), bad.to_vec());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod replace_file_tests {
    #[test]
    fn concurrent_saves_of_one_file_all_land() {
        let dir = std::env::temp_dir().join(format!("zwork-replace-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.json");
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for j in 0..25 {
                        super::replace_file(&path, format!("{{\"v\":{}}}", i * 100 + j).as_bytes()).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&text).is_ok(), "{text}");
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(leftovers, 1, "temp files left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
