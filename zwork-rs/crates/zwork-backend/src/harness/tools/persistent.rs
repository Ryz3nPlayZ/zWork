//! Persistent shell sessions for the own-model dev toolset.
//!
//! One long-lived shell per (chat, working directory) runs every foreground
//! `bash` call for that chat. After the first command (which pays the shell's
//! startup cost) each call is a few milliseconds instead of a fresh process,
//! and shell state carries over: `cd`, exported variables, an activated
//! virtualenv and shell functions stay in effect between calls, the way they
//! do in a developer's terminal.
//!
//! Safety properties:
//! - Every command runs with stdin from the null device, so a program that
//!   tries to read stdin (or prompt) can never eat framing bytes or hang on
//!   the command channel.
//! - Output framing uses a random per-command token written after the command
//!   finishes; the token can't collide with real output.
//! - Timeout or Stop kills the shell's whole process tree and drops the
//!   session; the next call starts a fresh shell in the original directory.
//! - Windows PowerShell is driven through small request files in a private
//!   temp folder (polling every few ms) so its stdin can stay closed and no
//!   quoting can mangle a command. Unix bash reads length-free line framing
//!   on fd 3 while its own stdin is `/dev/null`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(unix)]
use tokio::io::AsyncWriteExt;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::Mutex as AsyncMutex;

use crate::harness::agent_types::{AgentToolResult, AgentToolUpdateCallback};
use crate::harness::types::AbortSignal;

use super::bash::{append_status, format_output, kill_process_group};
use super::output_accumulator::{OutputAccumulator, OutputAccumulatorOptions};

/// Idle sessions are replaced after this long so state doesn't linger forever.
const SESSION_TTL: Duration = Duration::from_secs(15 * 60);
const UPDATE_INTERVAL: Duration = Duration::from_millis(100);
/// After a Windows command finishes, give its stderr pipe a moment to deliver
/// anything still in flight before the result is assembled.
const STDERR_GRACE: Duration = Duration::from_millis(15);

pub struct RunRequest<'a> {
    /// Usually the chat id: one persistent shell per chat and working directory.
    pub key: &'a str,
    pub cwd: &'a Path,
    pub env: &'a [(String, String)],
    pub command: &'a str,
    pub timeout_secs: Option<u64>,
    pub signal: Option<&'a AbortSignal>,
    pub on_update: &'a AgentToolUpdateCallback,
}

type Pool = Mutex<HashMap<String, Arc<AsyncMutex<SessionState>>>>;

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Pool key -> pid of the shell process currently serving it. Lets a
/// synchronous cleanup kill a session's process (which also unblocks any
/// pending pipe read) without taking the async session lock.
fn live_pids() -> &'static Mutex<HashMap<String, u32>> {
    static LIVE: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    LIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Kill the shell process for one pool key. Its next command starts fresh.
pub(super) fn kill_key(pool_key: &str) {
    let pid = live_pids().lock().unwrap_or_else(|e| e.into_inner()).remove(pool_key);
    if let Some(pid) = pid.filter(|p| *p != 0) {
        kill_process_group(pid);
    }
}

struct SessionState {
    pool_key: String,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    shell: Option<PersistentShell>,
    last_used: Instant,
}

impl SessionState {
    fn new(pool_key: String, cwd: PathBuf, env: Vec<(String, String)>) -> Self {
        Self { pool_key, cwd, env, shell: None, last_used: Instant::now() }
    }

    fn ensure_shell(&mut self) -> Result<&mut PersistentShell, String> {
        let stale = match self.shell.as_mut() {
            Some(shell) => shell.has_exited() || self.last_used.elapsed() > SESSION_TTL,
            None => false,
        };
        if stale {
            // Dropping kills the old shell and removes its temp files.
            self.shell = None;
        }
        if self.shell.is_none() {
            let shell = PersistentShell::spawn(&self.pool_key, &self.cwd, &self.env)?;
            if shell.pid != 0 {
                live_pids().lock().unwrap_or_else(|e| e.into_inner()).insert(self.pool_key.clone(), shell.pid);
            }
            self.shell = Some(shell);
        }
        Ok(self.shell.as_mut().expect("shell was just ensured"))
    }
}

/// The pool key for a session: the caller's key plus the working directory.
pub(super) fn pool_key(key: &str, cwd: &Path) -> String {
    format!("{}\u{0}{}", key, cwd.display())
}

/// Run one command in the persistent shell for `req.key` + `req.cwd`.
pub async fn run(req: RunRequest<'_>) -> Result<AgentToolResult, String> {
    let pool_key = pool_key(req.key, req.cwd);
    let handle = {
        let mut map = pool().lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 64 {
            map.retain(|_, h| Arc::strong_count(h) > 1);
        }
        map.entry(pool_key.clone())
            .or_insert_with(|| Arc::new(AsyncMutex::new(SessionState::new(pool_key.clone(), req.cwd.to_path_buf(), req.env.to_vec()))))
            .clone()
    };
    let mut state = handle.lock().await;
    // Stdin/out framing for the first command needs the shell alive.
    let shell = match state.ensure_shell() {
        Ok(shell) => shell,
        Err(e) => return Err(e),
    };
    let (result, alive) = execute_in_shell(shell, req.command, req.timeout_secs, req.signal, req.on_update).await;
    state.last_used = Instant::now();
    if !alive {
        state.shell = None;
    }
    result
}

/// Kill every live session (backend shutdown). Best effort.
pub fn kill_all() {
    let pids: Vec<u32> = live_pids().lock().unwrap_or_else(|e| e.into_inner()).drain().map(|(_, pid)| pid).collect();
    for pid in pids.into_iter().filter(|p| *p != 0) {
        kill_process_group(pid);
    }
    let handles: Vec<Arc<AsyncMutex<SessionState>>> = pool()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain()
        .map(|(_, h)| h)
        .collect();
    for handle in handles {
        if let Ok(mut state) = handle.try_lock() {
            state.shell = None;
        }
    }
}

struct PersistentShell {
    pool_key: String,
    child: Child,
    /// Unix: command channel to the bash driver. Windows drives commands
    /// through request files and keeps the shell's stdin on the null device.
    stdin: Option<ChildStdin>,
    stdout: ChildStdout,
    stderr: ChildStderr,
    pid: u32,
    counter: u64,
    #[cfg(windows)]
    dir: PathBuf,
}

fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(unix)]
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// PowerShell driver loop. Reads `request.txt` (a token), loads
/// `cmd_<token>.ps1`, runs it in the current scope via Invoke-Expression
/// (so state persists), then prints the completion marker on stdout.
#[cfg(windows)]
const PS_LOOP: &str = r#"$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ProgressPreference = 'SilentlyContinue'
$__zw_dir = __ZWORK_DIR__
$__zw_req = Join-Path $__zw_dir 'request.txt'
$__zw_tmp = Join-Path $__zw_dir 'request.tmp'
$__zw_parent = $null
try {
  $__zw_ppid = [int](Get-CimInstance Win32_Process -Filter ('ProcessId=' + $PID)).ParentProcessId
  if ($__zw_ppid -gt 0) { $__zw_parent = [System.Diagnostics.Process]::GetProcessById($__zw_ppid) }
} catch { }
while ($true) {
  while (-not [System.IO.File]::Exists($__zw_req)) {
    if ($null -ne $__zw_parent -and $__zw_parent.HasExited) { exit 0 }
    Start-Sleep -Milliseconds 10
  }
  try { $__zw_token = [System.IO.File]::ReadAllText($__zw_req, [System.Text.Encoding]::UTF8).Trim() } catch { continue }
  try { [System.IO.File]::Delete($__zw_req) } catch { }
  $__zw_script = Join-Path $__zw_dir ('cmd_' + $__zw_token + '.ps1')
  try {
    $__zw_text = [System.IO.File]::ReadAllText($__zw_script, [System.Text.Encoding]::UTF8)
    [System.IO.File]::Delete($__zw_script)
  } catch { continue }
  $global:LASTEXITCODE = $null
  $__zw_ok = $true
  try { Invoke-Expression $__zw_text; $__zw_ok = $? } catch { $__zw_ok = $false; [Console]::Error.WriteLine($_.Exception.Message) }
  $__zw_code = 0
  if ($LASTEXITCODE -ne $null -and $LASTEXITCODE -ne 0) { $__zw_code = $LASTEXITCODE } elseif (-not $__zw_ok) { $__zw_code = 1 }
  $global:LASTEXITCODE = $null
  [Console]::Out.Write('__ZWORK_DONE_' + $__zw_token + '__ ' + $__zw_code + "`n")
  [Console]::Out.Flush()
}
"#;

/// Unix bash driver loop: each request is `token`, the command text, then a
/// terminator line carrying the token. The command runs with stdin from
/// /dev/null and fd 3 closed; state (cd, exports, functions) persists.
#[cfg(unix)]
fn unix_loop_script() -> &'static str {
    r#"exec 3<&0
while IFS= read -r __zw_tok <&3; do
  __zw_cmd=''
  while IFS= read -r __zw_l <&3; do
    if [ "$__zw_l" = "__ZWORK_CMD_END_${__zw_tok}__" ]; then break; fi
    __zw_cmd="${__zw_cmd}${__zw_l}"$'\n'
  done
  eval "$__zw_cmd" </dev/null 2>&1 3<&-
  __zw_code=$?
  printf '__ZWORK_DONE_%s__ %d\n' "$__zw_tok" "$__zw_code"
done
"#
}

impl PersistentShell {
    fn spawn(pool_key: &str, cwd: &Path, env: &[(String, String)]) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let dir = std::env::temp_dir().join(format!("zwork-shell-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to prepare shell folder: {e}"))?;
            let script_path = dir.join("loop.ps1");
            let loop_text = format!("\u{feff}{}", PS_LOOP.replace("__ZWORK_DIR__", &ps_quote(&dir.to_string_lossy())));
            std::fs::write(&script_path, loop_text).map_err(|e| format!("Failed to write shell driver: {e}"))?;
            let mut cmd = tokio::process::Command::new("powershell.exe");
            cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&script_path)
                .current_dir(cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            for (k, v) in env {
                cmd.env(k, v);
            }
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
            let mut child = cmd.spawn().map_err(|e| format!("Failed to spawn bash: {e}"))?;
            let pid = child.id().unwrap_or(0);
            let stdout = child.stdout.take().ok_or("Failed to open shell stdout")?;
            let stderr = child.stderr.take().ok_or("Failed to open shell stderr")?;
            Ok(Self { pool_key: pool_key.to_string(), child, stdin: None, stdout, stderr, pid, counter: 0, dir })
        }
        #[cfg(unix)]
        {
            let mut cmd = tokio::process::Command::new("bash");
            cmd.args(["--noprofile", "--norc", "-c", unix_loop_script()])
                .current_dir(cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            for (k, v) in env {
                cmd.env(k, v);
            }
            cmd.process_group(0);
            let mut child = cmd.spawn().map_err(|e| format!("Failed to spawn bash: {e}"))?;
            let pid = child.id().unwrap_or(0);
            let stdin = child.stdin.take().ok_or("Failed to open shell stdin")?;
            let stdout = child.stdout.take().ok_or("Failed to open shell stdout")?;
            let stderr = child.stderr.take().ok_or("Failed to open shell stderr")?;
            Ok(Self { pool_key: pool_key.to_string(), child, stdin: Some(stdin), stdout, stderr, pid, counter: 0 })
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = (pool_key, cwd, env);
            Err("Persistent shells are not supported on this platform.".into())
        }
    }

    fn has_exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    fn next_token(&mut self) -> String {
        self.counter += 1;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("{:x}{:x}", nanos, self.counter)
    }

    /// Send one command to the shell; returns the token embedded in its
    /// completion marker.
    async fn send(&mut self, command: &str) -> Result<String, String> {
        let token = self.next_token();
        #[cfg(windows)]
        {
            let script_path = self.dir.join(format!("cmd_{token}.ps1"));
            std::fs::write(&script_path, command.as_bytes()).map_err(|e| format!("Failed to send command to shell: {e}"))?;
            let tmp = self.dir.join("request.tmp");
            let req = self.dir.join("request.txt");
            std::fs::write(&tmp, token.as_bytes()).map_err(|e| format!("Failed to send command to shell: {e}"))?;
            let _ = std::fs::remove_file(&req);
            std::fs::rename(&tmp, &req).map_err(|e| format!("Failed to send command to shell: {e}"))?;
        }
        #[cfg(unix)]
        {
            let mut body = String::with_capacity(command.len() + 128);
            body.push_str(&token);
            body.push('\n');
            body.push_str(command);
            body.push('\n');
            body.push_str(&format!("__ZWORK_CMD_END_{token}__\n"));
            let stdin = self.stdin.as_mut().ok_or("Shell stdin is not available")?;
            stdin
                .write_all(body.as_bytes())
                .await
                .map_err(|e| format!("Failed to send command to shell: {e}"))?;
            stdin.flush().await.map_err(|e| format!("Failed to send command to shell: {e}"))?;
        }
        Ok(token)
    }

    fn kill(&mut self) {
        if self.pid != 0 {
            kill_process_group(self.pid);
        }
        let _ = self.child.start_kill();
    }
}

impl Drop for PersistentShell {
    fn drop(&mut self) {
        if !self.has_exited() {
            self.kill();
        }
        {
            let mut live = live_pids().lock().unwrap_or_else(|e| e.into_inner());
            if live.get(&self.pool_key) == Some(&self.pid) {
                live.remove(&self.pool_key);
            }
        }
        #[cfg(windows)]
        {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

enum End {
    /// Completion marker seen, with the exit code it reported.
    Done(i32),
    /// The shell's stdout closed (the command exited the shell, or it crashed).
    Eof,
    Aborted,
    TimedOut(u64),
}

/// Run a command through an already-spawned shell. Returns the tool result
/// and whether the shell is still usable afterwards.
async fn execute_in_shell(
    shell: &mut PersistentShell,
    command: &str,
    timeout_secs: Option<u64>,
    signal: Option<&AbortSignal>,
    on_update: &AgentToolUpdateCallback,
) -> (Result<AgentToolResult, String>, bool) {
    let token = match shell.send(command).await {
        Ok(token) => token,
        Err(e) => return (Err(e), false),
    };
    let prefix = format!("__ZWORK_DONE_{token}__ ");
    let prefix = prefix.as_bytes().to_vec();

    let output = Arc::new(Mutex::new(OutputAccumulator::new(OutputAccumulatorOptions {
        temp_file_prefix: Some("zwork-bash".into()),
        ..Default::default()
    })));
    on_update(AgentToolResult { content: vec![], details: serde_json::Value::Null, usage: None, terminate: None });

    let mut pending_stdout: Vec<u8> = Vec::new();
    let stdout_open = true;
    let mut stderr_open = true;
    let mut dirty = false;
    let mut out_buf = [0u8; 16384];
    let mut err_buf = [0u8; 8192];
    let deadline = timeout_secs.map(|secs| tokio::time::Instant::now() + Duration::from_secs(secs));
    let mut tick = tokio::time::interval(UPDATE_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await; // consume the immediate first tick

    let emit = |dirty: &mut bool, output: &Arc<Mutex<OutputAccumulator>>| {
        if !*dirty {
            return;
        }
        *dirty = false;
        let snapshot = {
            let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
            acc.snapshot(true)
        };
        on_update(
            AgentToolResult::text(snapshot.content.clone()).with_details(serde_json::json!({
                "truncation": if snapshot.truncation.truncated { serde_json::json!(snapshot.truncation) } else { serde_json::Value::Null },
                "fullOutputPath": snapshot.full_output_path,
            })),
        );
    };

    let end = loop {
        tokio::select! {
            biased;
            _ = async {
                match signal {
                    Some(s) => s.cancelled().await,
                    None => std::future::pending::<()>().await,
                }
            } => break End::Aborted,
            _ = async {
                match deadline {
                    Some(d) => tokio::time::sleep_until(d).await,
                    None => std::future::pending::<()>().await,
                }
            } => break End::TimedOut(timeout_secs.unwrap_or(0)),
            r = shell.stdout.read(&mut out_buf), if stdout_open => {
                match r {
                    Ok(0) | Err(_) => break End::Eof,
                    Ok(n) => {
                        pending_stdout.extend_from_slice(&out_buf[..n]);
                        if let Some(i) = find_subslice(&pending_stdout, &prefix) {
                            let code_start = i + prefix.len();
                            if let Some(rel) = pending_stdout[code_start..].iter().position(|b| *b == b'\n') {
                                let code_text = String::from_utf8_lossy(&pending_stdout[code_start..code_start + rel]);
                                let code: i32 = code_text.trim().parse().unwrap_or(1);
                                let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                                acc.append(&pending_stdout[..i]);
                                pending_stdout.clear();
                                drop(acc);
                                break End::Done(code);
                            }
                        } else {
                            // Flush everything except a possible partial marker at the tail.
                            let keep = prefix.len().saturating_sub(1);
                            if pending_stdout.len() > keep {
                                let flush = pending_stdout.len() - keep;
                                let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                                acc.append(&pending_stdout[..flush]);
                                pending_stdout.drain(..flush);
                                dirty = true;
                            }
                        }
                    }
                }
            }
            r = shell.stderr.read(&mut err_buf), if stderr_open => {
                match r {
                    Ok(0) | Err(_) => { stderr_open = false; }
                    Ok(n) => {
                        let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                        acc.append(&err_buf[..n]);
                        dirty = true;
                    }
                }
            }
            _ = tick.tick() => {
                emit(&mut dirty, &output);
            }
        }
    };

    // If the command didn't finish normally, anything still held back as a
    // possible partial marker is real output: include it in the snapshot.
    if !matches!(end, End::Done(_)) && !pending_stdout.is_empty() {
        let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
        acc.append(&pending_stdout);
        pending_stdout.clear();
    }
    let alive = match end {
        End::Done(code) => {
            // Give stderr a brief chance to deliver anything still in flight.
            #[cfg(windows)]
            if stderr_open {
                let grace_end = tokio::time::Instant::now() + STDERR_GRACE;
                loop {
                    tokio::select! {
                        r = shell.stderr.read(&mut err_buf) => {
                            match r {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                                    acc.append(&err_buf[..n]);
                                }
                            }
                        }
                        _ = tokio::time::sleep_until(grace_end) => break,
                    }
                }
            }
            let (snapshot, last_line_bytes) = {
                let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                acc.finish();
                (acc.snapshot(true), acc.last_line_bytes())
            };
            let (text, details) = format_output(&snapshot, last_line_bytes, "(no output)");
            let result = if code == 0 {
                Ok(AgentToolResult::text(text).with_details(details))
            } else {
                Err(append_status(&text, &format!("Command exited with code {code}")))
            };
            (result, true)
        }
        End::Eof => {
            // The command ended the shell itself (`exit`, crash, ...). Reap it.
            let status = tokio::time::timeout(Duration::from_secs(3), shell.child.wait()).await.ok().and_then(|r| r.ok());
            let code = status.and_then(|s| s.code());
            // Grab anything still buffered on stderr before reporting.
            if stderr_open {
                let grace_end = tokio::time::Instant::now() + Duration::from_millis(50);
                loop {
                    tokio::select! {
                        r = shell.stderr.read(&mut err_buf) => {
                            match r {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                                    acc.append(&err_buf[..n]);
                                }
                            }
                        }
                        _ = tokio::time::sleep_until(grace_end) => break,
                    }
                }
            }
            let (snapshot, last_line_bytes) = {
                let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                acc.finish();
                (acc.snapshot(true), acc.last_line_bytes())
            };
            let (text, details) = format_output(&snapshot, last_line_bytes, "(no output)");
            let result = match code {
                Some(0) => Ok(AgentToolResult::text(text).with_details(details)),
                Some(c) => Err(append_status(&text, &format!("Command exited with code {c}"))),
                None => Err(append_status(&text, "Command terminated without an exit code")),
            };
            (result, false)
        }
        End::Aborted | End::TimedOut(_) => {
            shell.kill();
            let _ = tokio::time::timeout(Duration::from_secs(2), shell.child.wait()).await;
            let (snapshot, last_line_bytes) = {
                let mut acc = output.lock().unwrap_or_else(|e| e.into_inner());
                acc.finish();
                (acc.snapshot(true), acc.last_line_bytes())
            };
            let (text, _) = format_output(&snapshot, last_line_bytes, "");
            let result = match end {
                End::Aborted => Err(append_status(&text, "Command aborted")),
                End::TimedOut(secs) => Err(append_status(&text, &format!("Command timed out after {secs} seconds"))),
                _ => unreachable!(),
            };
            (result, false)
        }
    };

    if let Ok(mut acc) = output.lock() {
        acc.close_temp_file();
    }
    alive
}

#[cfg(test)]
mod tests {
    use super::super::bash::BashTool;
    use super::*;
    use crate::harness::agent_types::AgentTool;
    use std::sync::Arc;

    fn noop() -> AgentToolUpdateCallback {
        Arc::new(|_| {})
    }

    fn tool(dir: &Path, key: &str) -> BashTool {
        BashTool::new(dir).with_persistent_shell(key).with_background(true).with_default_timeout(30)
    }

    /// Kills this test's shell process when the test ends (even on panic).
    /// Necessary because tokio's Windows pipe reads block a worker until the
    /// child closes its pipes, which would stall the runtime's shutdown.
    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            super::kill_key(&self.0);
        }
    }
    fn cleanup(key: &str, dir: &Path) -> Cleanup {
        Cleanup(super::pool_key(key, dir))
    }

    fn tmpdir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zwork-persistent-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        dir
    }

    fn setup(tag: &str) -> (PathBuf, Cleanup, BashTool) {
        let dir = tmpdir();
        let key = format!("test-{tag}-{}", uuid::Uuid::new_v4());
        let cleanup = cleanup(&key, &dir);
        let t = tool(&dir, &key);
        (dir, cleanup, t)
    }

    #[tokio::test]
    async fn state_and_process_carry_over_between_calls() {
        let (dir, _cleanup, t) = setup("state");
        let (set, dir_out, pid_cmd) = if cfg!(windows) {
            (
                "$x = 41; Set-Location sub; Write-Output \"pid=$PID\"",
                "Write-Output \"val=$x\"; Write-Output (\"dir=\" + (Split-Path -Leaf (Get-Location).Path)); Write-Output \"pid=$PID\"",
                "Write-Output \"pid=$PID\"",
            )
        } else {
            (
                "x=41; cd sub; echo \"pid=$$\"",
                "echo \"val=$x\"; echo \"dir=$(basename \"$PWD\")\"; echo \"pid=$$\"",
                "echo \"pid=$$\"",
            )
        };
        let first = t.execute("1", serde_json::json!({ "command": set }), None, noop()).await.unwrap().text_content();
        let second = t.execute("2", serde_json::json!({ "command": dir_out }), None, noop()).await.unwrap().text_content();
        assert!(second.contains("val=41"), "variable did not persist: {second}");
        assert!(second.contains("dir=sub"), "cd did not persist: {second}");
        let pid1 = first.lines().find_map(|l| l.strip_prefix("pid="));
        let pid2 = second.lines().find_map(|l| l.strip_prefix("pid="));
        assert!(pid1.is_some() && pid1 == pid2, "expected the same shell process: {first:?} vs {second:?}");
        // A third call still uses the same live process.
        let third = t.execute("3", serde_json::json!({ "command": pid_cmd }), None, noop()).await.unwrap().text_content();
        assert_eq!(third.lines().find_map(|l| l.strip_prefix("pid=")), pid2, "{third}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn nonzero_exit_keeps_session_usable_and_stdin_is_null() {
        let (dir, _cleanup, t) = setup("exit");
        let (fails, stdin_cmd, alive) = if cfg!(windows) {
            (
                "Write-Output boom; cmd /c exit 3",
                "$line = [Console]::In.ReadLine(); Write-Output (\"eof=\" + ($null -eq $line))",
                "Write-Output still-alive",
            )
        } else {
            ("echo boom; (exit 3)", "read line; echo \"eof=$?\"", "echo still-alive")
        };
        let err = t.execute("1", serde_json::json!({ "command": fails }), None, noop()).await.unwrap_err();
        assert!(err.contains("boom"), "{err}");
        assert!(err.contains("Command exited with code 3"), "{err}");
        let ok = t.execute("2", serde_json::json!({ "command": alive }), None, noop()).await.unwrap();
        assert_eq!(ok.text_content(), "still-alive\n");
        let out = t.execute("3", serde_json::json!({ "command": stdin_cmd }), None, noop()).await.unwrap().text_content();
        let lower = out.to_lowercase();
        assert!(lower.contains("eof=true") || out.contains("eof=1"), "stdin was not null: {out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn exit_ends_the_session_and_the_next_call_starts_fresh() {
        let (dir, _cleanup, t) = setup("quit");
        let (quit, again) = if cfg!(windows) {
            ("Write-Output bye; exit 7", "Write-Output again")
        } else {
            ("echo bye; exit 7", "echo again")
        };
        let err = t.execute("1", serde_json::json!({ "command": quit }), None, noop()).await.unwrap_err();
        assert!(err.contains("Command exited with code 7"), "{err}");
        // On Unix the merged output before `exit` is kept; PowerShell may drop
        // pipeline output that was never flushed before the process exits.
        if cfg!(unix) {
            assert!(err.contains("bye"), "{err}");
        }
        let ok = t.execute("2", serde_json::json!({ "command": again }), None, noop()).await.unwrap();
        assert_eq!(ok.text_content(), "again\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn timeout_kills_the_shell_and_resets_state() {
        let (dir, _cleanup, t) = setup("timeout");
        let (slow, check) = if cfg!(windows) {
            ("$x = 5; Write-Output waiting; Start-Sleep 20", "Write-Output (\"x=\" + $x)")
        } else {
            ("x=5; echo waiting; sleep 20", "echo \"x=$x\"")
        };
        // Warm the shell so the 1-second timeout starts after startup.
        let warm = if cfg!(windows) { "Write-Output warm" } else { "echo warm" };
        t.execute("0", serde_json::json!({ "command": warm }), None, noop()).await.unwrap();
        let started = Instant::now();
        let err = t.execute("1", serde_json::json!({ "command": slow, "timeout": 1 }), None, noop()).await.unwrap_err();
        assert!(err.contains("Command timed out after 1 seconds"), "{err}");
        assert!(err.contains("waiting"), "output before timeout should be kept: {err}");
        assert!(started.elapsed() < Duration::from_secs(8), "timeout took {:?}", started.elapsed());
        // A fresh shell: the variable set before the timeout is gone.
        let out = t.execute("2", serde_json::json!({ "command": check }), None, noop()).await.unwrap().text_content();
        assert_eq!(out.trim(), "x=");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn output_with_marker_like_text_and_streaming_updates() {
        let (dir, _cleanup, t) = setup("stream");
        // Warm the shell so the first output arrives during the sleep below.
        let warm = if cfg!(windows) { "Write-Output warm" } else { "echo warm" };
        t.execute("0", serde_json::json!({ "command": warm }), None, noop()).await.unwrap();
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let s = seen.clone();
        let cb: AgentToolUpdateCallback = Arc::new(move |r| s.lock().unwrap_or_else(|e| e.into_inner()).push(r.text_content()));
        let command = if cfg!(windows) {
            "Write-Output '__ZWORK_DONE_not-the-token__ 1'; Write-Output ('first-' + ('x' * 80)); Start-Sleep -Milliseconds 450; Write-Output second"
        } else {
            "echo '__ZWORK_DONE_not-the-token__ 1'; printf 'first-'; i=0; while [ $i -lt 80 ]; do printf x; i=$((i+1)); done; printf '\\n'; sleep 0.45; echo second"
        };
        let out = t.execute("1", serde_json::json!({ "command": command }), None, cb).await.unwrap().text_content();
        assert!(out.contains("__ZWORK_DONE_not-the-token__ 1"), "marker-like text must be returned verbatim: {out}");
        assert!(out.contains("first-") && out.contains("second"), "{out}");
        let seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        assert!(seen.iter().any(|s| s.contains("first-") && !s.contains("second")), "no intermediate streamed update: {seen:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn commands_with_quotes_multiline_and_empty_output() {
        let (dir, _cleanup, t) = setup("quote");
        let (multi, empty, quoted) = if cfg!(windows) {
            (
                "$s = \"héllo 'q'\"; if ($true) {\n  Write-Output \"multi=$s\"\n}",
                "$null = 1",
                "Write-Output \"a`tb & c\"",
            )
        } else {
            ("s=\"héllo 'q'\"\nif true; then\n  echo \"multi=$s\"\nfi", "true", "printf '%s\\n' \"a\\tb & c\"")
        };
        let out = t.execute("1", serde_json::json!({ "command": multi }), None, noop()).await.unwrap().text_content();
        assert!(out.contains("multi=héllo 'q'"), "{out}");
        let out = t.execute("2", serde_json::json!({ "command": empty }), None, noop()).await.unwrap().text_content();
        assert_eq!(out, "(no output)");
        let out = t.execute("3", serde_json::json!({ "command": quoted }), None, noop()).await.unwrap().text_content();
        assert!(out.contains('a') && out.contains('&') && out.contains('c'), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn abort_stops_the_running_command() {
        let (dir, _cleanup, t) = setup("abort");
        // Warm the shell so the command is actually running when Stop fires.
        let warm = if cfg!(windows) { "Write-Output warm" } else { "echo warm" };
        t.execute("0", serde_json::json!({ "command": warm }), None, noop()).await.unwrap();
        let signal = AbortSignal::new();
        let s2 = signal.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            s2.abort();
        });
        let cmd = if cfg!(windows) { "Write-Output partial; Start-Sleep 20" } else { "echo partial; sleep 20" };
        let started = Instant::now();
        let err = t.execute("1", serde_json::json!({ "command": cmd }), Some(&signal), noop()).await.unwrap_err();
        assert!(err.contains("Command aborted"), "{err}");
        assert!(err.contains("partial"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(8), "abort took {:?}", started.elapsed());
        // Session was reset; a new command works.
        let ok_cmd = if cfg!(windows) { "Write-Output ok" } else { "echo ok" };
        let ok = t.execute("2", serde_json::json!({ "command": ok_cmd }), None, noop()).await.unwrap();
        assert_eq!(ok.text_content(), "ok\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
