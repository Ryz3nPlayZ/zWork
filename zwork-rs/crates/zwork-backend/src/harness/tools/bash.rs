//! Port of pi `core/tools/bash.ts` + `utils/shell.ts`.
//!
//! The command runs in its own process group via `bash -c`; on abort or
//! timeout the whole group is killed with SIGKILL. On Windows, where `bash`
//! is missing or WSL's launcher, it runs in PowerShell (see `shell_command`). stdout and stderr are
//! merged into an [`OutputAccumulator`], and `on_update` is throttled to
//! one snapshot per 100ms.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::harness::agent_types::{AgentTool, AgentToolResult, AgentToolUpdateCallback, ToolFuture};
use crate::harness::types::{AbortSignal, UserContent};

use super::output_accumulator::{OutputAccumulator, OutputAccumulatorOptions, OutputSnapshot};
use super::truncate::{format_size, TruncatedBy, DEFAULT_MAX_BYTES, DEFAULT_MAX_LINES};

#[cfg(not(windows))]
pub const BASH_SNIPPET: &str = "Execute bash commands (ls, grep, find, etc.)";
#[cfg(windows)]
pub const BASH_SNIPPET: &str = "Execute PowerShell commands (Get-ChildItem, Select-String, etc.); this computer runs Windows";
#[cfg(not(windows))]
const SHELL_NAME: &str = "a bash command";
#[cfg(windows)]
const SHELL_NAME: &str = "a PowerShell command (this computer runs Windows; use PowerShell syntax, not bash)";
pub const BASH_UPDATE_THROTTLE_MS: u64 = 100;

pub struct BashTool {
    cwd: PathBuf,
    /// Prepended to every command (pi `commandPrefix`), e.g. shell setup.
    command_prefix: Option<String>,
    /// Extra environment for the child.
    env: Vec<(String, String)>,
    description: String,
    /// Timeout applied when the caller gives none. `None` keeps the old
    /// behavior (wait until the command finishes or the user stops the turn).
    default_timeout_secs: Option<u64>,
    /// Accept `run_in_background: true` and hand the process to the
    /// background shell registry instead of waiting for it.
    allow_background: bool,
    /// When set, foreground commands run in a persistent shell keyed by this
    /// value (plus the working directory) instead of a fresh process each call.
    persistent_key: Option<String>,
}

impl BashTool {
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        let mut tool = Self {
            cwd: cwd.into(),
            command_prefix: None,
            env: Vec::new(),
            description: String::new(),
            default_timeout_secs: None,
            allow_background: false,
            persistent_key: None,
        };
        tool.description = tool.rendered_description();
        tool
    }

    pub fn with_command_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.command_prefix = Some(prefix.into());
        self
    }

    pub fn with_env(mut self, env: Vec<(String, String)>) -> Self {
        self.env = env;
        self
    }

    /// Default timeout for commands that don't pass `timeout` (`0` still
    /// disables the timeout for one call).
    pub fn with_default_timeout(mut self, secs: u64) -> Self {
        if secs > 0 {
            self.default_timeout_secs = Some(secs);
        }
        self.description = self.rendered_description();
        self
    }

    /// Allow `run_in_background: true` (used by the own-model dev toolset).
    pub fn with_background(mut self, allow: bool) -> Self {
        self.allow_background = allow;
        self.description = self.rendered_description();
        self
    }

    /// Run foreground commands in a persistent shell session keyed by `key`
    /// (the chat id), so state carries over and startup is paid only once.
    pub fn with_persistent_shell(mut self, key: impl Into<String>) -> Self {
        self.persistent_key = Some(key.into());
        self.description = self.rendered_description();
        self
    }

    fn rendered_description(&self) -> String {
        let mut text = format!(
            "Execute {} in the current working directory. Returns stdout and stderr. Output is truncated to last {} lines or {}KB (whichever is hit first). If truncated, full output is saved to a temp file. Optionally provide a timeout in seconds.",
            SHELL_NAME,
            DEFAULT_MAX_LINES,
            DEFAULT_MAX_BYTES / 1024
        );
        if let Some(secs) = self.default_timeout_secs {
            text.push_str(&format!(" Commands time out after {secs} seconds by default; pass timeout to change it (0 disables the timeout)."));
        }
        if self.allow_background {
            text.push_str(" Set run_in_background to true to start a long-running process (dev server, watcher, build) and return a shell id immediately; read its output with bash_output and stop it with kill_shell.");
        }
        if self.persistent_key.is_some() {
            text.push_str(" Commands run in a persistent shell session: the working directory, environment variables and shell state (like an activated virtualenv) carry over between bash calls; cd stays in effect. Background commands start in the working directory.");
        }
        text
    }
}

/// Hard ceiling for a caller-supplied timeout: a stuck command never pins a
/// turn for longer than this.
pub const MAX_TIMEOUT_SECS: u64 = 3600;

#[derive(serde::Deserialize)]
struct BashArgs {
    command: String,
    #[serde(default)]
    timeout: Option<f64>,
    #[serde(default, alias = "runInBackground", alias = "background")]
    run_in_background: Option<bool>,
}

#[cfg(unix)]
pub(super) fn kill_process_group(pid: u32) {
    use nix::sys::signal::{killpg, Signal};
    use nix::unistd::Pid;
    let pgid = Pid::from_raw(pid as i32);
    if killpg(pgid, Signal::SIGKILL).is_err() {
        let _ = nix::sys::signal::kill(pgid, Signal::SIGKILL);
    }
}

#[cfg(not(windows))]
pub(super) fn shell_command(command: &str) -> Command {
    let mut c = Command::new("bash");
    c.arg("-c").arg(command);
    c
}

/// PowerShell ships with every Windows. The script travels base64-encoded so
/// no quoting can mangle it, but as a plain -Command that decodes it:
/// -EncodedCommand makes PowerShell write errors to stderr as CLIXML. Output is
/// UTF-8 (the default OEM code page garbles non-ASCII) with no progress bars.
#[cfg(windows)]
pub(super) fn shell_command(command: &str) -> Command {
    use base64::Engine;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let b64 = base64::engine::general_purpose::STANDARD.encode(command);
    let mut c = Command::new("powershell.exe");
    c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"])
        .arg(format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $ProgressPreference = 'SilentlyContinue'; \
             Invoke-Expression ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{b64}')))"
        ))
        .creation_flags(CREATE_NO_WINDOW);
    c
}

/// Windows has no process groups to signal; `taskkill /T` takes down the
/// command's whole process tree instead.
#[cfg(windows)]
pub(super) fn kill_process_group(pid: u32) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// Kills the command's process group if the tool future is dropped mid-run
/// (the user pressed Stop and the turn task was aborted). `kill_on_drop`
/// only reaches `bash` itself, not the build/test processes it spawned.
/// Disarmed once the command exits, so `nohup … &` servers survive.
struct GroupGuard(Option<u32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.0.take().filter(|p| *p != 0) {
            kill_process_group(pid);
        }
    }
}

/// How long to keep reading output after the shell itself has exited.
const PIPE_DRAIN_GRACE: Duration = Duration::from_secs(2);

/// Wait for the pipe readers to reach end of output, but only briefly once
/// the shell has exited. A program the command left running holds the pipes
/// open for as long as it runs: on Windows that is any desktop app started
/// straight from PowerShell (`notepad notes.txt`, `excel report.xlsx`), and
/// the chat used to sit on "Working" until the user closed that app.
async fn drain_pipes(handles: [tokio::task::JoinHandle<()>; 2], grace: Duration) {
    let deadline = tokio::time::Instant::now() + grace;
    for mut h in handles {
        if tokio::time::timeout_at(deadline, &mut h).await.is_err() {
            h.abort();
        }
    }
}

enum ExecOutcome {
    Exited(Option<i32>),
    Aborted,
    TimedOut(u64),
}

struct Updater {
    on_update: AgentToolUpdateCallback,
    last_update_at: Option<Instant>,
    dirty: bool,
}

impl Updater {
    fn emit(&mut self, output: &mut OutputAccumulator) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.last_update_at = Some(Instant::now());
        let snapshot = output.snapshot(true);
        (self.on_update)(AgentToolResult {
            content: vec![UserContent::text(snapshot.content.clone())],
            details: json!({
                "truncation": if snapshot.truncation.truncated { json!(snapshot.truncation) } else { Value::Null },
                "fullOutputPath": snapshot.full_output_path,
            }),
            usage: None,
            terminate: None,
        });
    }

    /// Returns `true` when a snapshot should be emitted now, `false` when the
    /// caller should wait for the throttle window.
    fn mark_dirty(&mut self) -> bool {
        self.dirty = true;
        match self.last_update_at {
            Some(t) => t.elapsed() >= Duration::from_millis(BASH_UPDATE_THROTTLE_MS),
            None => true,
        }
    }
}

pub(super) fn format_output(snapshot: &OutputSnapshot, last_line_bytes: usize, empty_text: &str) -> (String, Value) {
    let truncation = &snapshot.truncation;
    let mut text = if snapshot.content.is_empty() { empty_text.to_string() } else { snapshot.content.clone() };
    let mut details = Value::Null;
    if truncation.truncated {
        details = json!({ "truncation": truncation, "fullOutputPath": snapshot.full_output_path });
        let start_line = truncation.total_lines - truncation.output_lines + 1;
        let end_line = truncation.total_lines;
        let full = snapshot.full_output_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        if truncation.last_line_partial {
            text.push_str(&format!(
                "\n\n[Showing last {} of line {end_line} (line is {}). Full output: {full}]",
                format_size(truncation.output_bytes),
                format_size(last_line_bytes)
            ));
        } else if truncation.truncated_by == Some(TruncatedBy::Lines) {
            text.push_str(&format!(
                "\n\n[Showing lines {start_line}-{end_line} of {}. Full output: {full}]",
                truncation.total_lines
            ));
        } else {
            text.push_str(&format!(
                "\n\n[Showing lines {start_line}-{end_line} of {} ({} limit). Full output: {full}]",
                truncation.total_lines,
                format_size(DEFAULT_MAX_BYTES)
            ));
        }
    }
    (text, details)
}

pub(super) fn append_status(text: &str, status: &str) -> String {
    if text.is_empty() {
        status.to_string()
    } else {
        format!("{text}\n\n{status}")
    }
}

/// Spawn a detached background process and hand it to the shell registry.
/// The child is not tied to this future: it keeps running after the call
/// returns and across turns, until it exits or `kill_shell` stops it.
async fn start_background(cwd: &std::path::Path, env: &[(String, String)], command: &str) -> Result<AgentToolResult, String> {
    let mut cmd = shell_command(command);
    cmd.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let child = cmd.spawn().map_err(|e| format!("Failed to spawn background shell: {e}"))?;
    let pid = child.id().unwrap_or(0);
    let shell_id = super::background::start(command, child);
    Ok(AgentToolResult::text(format!(
        "Started background shell {shell_id} (pid {pid}). Read its output with bash_output(shell_id: \"{shell_id}\") and stop it with kill_shell(shell_id: \"{shell_id}\")."
    ))
    .with_details(json!({ "shell_id": shell_id, "pid": pid, "background": true })))
}

impl AgentTool for BashTool {
    fn name(&self) -> &str {
        "bash"
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn parameters(&self) -> Value {
        let timeout_desc = match self.default_timeout_secs {
            Some(secs) => format!("Timeout in seconds (optional, defaults to {secs}; 0 disables the timeout)"),
            None => "Timeout in seconds (optional, no default timeout)".to_string(),
        };
        let mut props = serde_json::Map::new();
        props.insert("command".into(), json!({ "type": "string", "description": "Shell command to execute" }));
        props.insert("timeout".into(), json!({ "type": "number", "description": timeout_desc }));
        if self.allow_background {
            props.insert(
                "run_in_background".into(),
                json!({
                    "type": "boolean",
                    "description": "Start the command in the background and return immediately with a shell id (for dev servers, watchers and long builds). Read its output with bash_output and stop it with kill_shell."
                }),
            );
        }
        json!({
            "type": "object",
            "properties": props,
            "required": ["command"]
        })
    }
    fn prompt_snippet(&self) -> Option<&str> {
        Some(BASH_SNIPPET)
    }
    fn execute<'a>(&'a self, _id: &'a str, params: Value, signal: Option<&'a AbortSignal>, on_update: AgentToolUpdateCallback) -> ToolFuture<'a> {
        Box::pin(async move {
            let args: BashArgs = serde_json::from_value(params).map_err(|e| format!("Invalid bash arguments: {e}"))?;
            let command = match &self.command_prefix {
                Some(p) => format!("{p}\n{}", args.command),
                None => args.command.clone(),
            };
            // Omitted timeout → the tool's default (none unless set by the
            // own-model dev toolset); explicit 0 → no timeout; positive values
            // are capped so a stuck command can't pin the turn for hours.
            let timeout_secs = match args.timeout {
                Some(t) if t > 0.0 => Some((t.ceil() as u64).min(MAX_TIMEOUT_SECS)),
                Some(_) => None,
                None => self.default_timeout_secs.map(|s| s.min(MAX_TIMEOUT_SECS)),
            };

            if args.run_in_background.unwrap_or(false) && self.allow_background {
                return start_background(&self.cwd, &self.env, &command).await;
            }

            if let Some(key) = &self.persistent_key {
                return super::persistent::run(super::persistent::RunRequest {
                    key,
                    cwd: &self.cwd,
                    env: &self.env,
                    command: &command,
                    timeout_secs,
                    signal,
                    on_update: &on_update,
                })
                .await;
            }

            let output = Arc::new(Mutex::new(OutputAccumulator::new(OutputAccumulatorOptions {
                temp_file_prefix: Some("zwork-bash".into()),
                ..Default::default()
            })));
            let updater = Arc::new(Mutex::new(Updater { on_update: on_update.clone(), last_update_at: None, dirty: false }));
            on_update(AgentToolResult { content: vec![], details: Value::Null, usage: None, terminate: None });

            let mut cmd = shell_command(&command);
            cmd.current_dir(&self.cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            #[cfg(unix)]
            cmd.process_group(0);
            cmd.kill_on_drop(true);
            for (k, v) in &self.env {
                cmd.env(k, v);
            }
            let mut child = cmd.spawn().map_err(|e| format!("Failed to spawn bash: {e}"))?;
            let pid = child.id().unwrap_or(0);
            let mut guard = GroupGuard(Some(pid));
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();

            // Pump both pipes into the accumulator; schedule throttled updates.
            let (delay_tx, mut delay_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
            fn pump<R: AsyncReadExt + Unpin + Send + 'static>(
                reader: Option<R>,
                output: Arc<Mutex<OutputAccumulator>>,
                updater: Arc<Mutex<Updater>>,
                delay_tx: tokio::sync::mpsc::UnboundedSender<()>,
            ) -> tokio::task::JoinHandle<()> {
                tokio::spawn(async move {
                    let Some(mut reader) = reader else { return };
                    let mut buf = [0u8; 8192];
                    loop {
                        match reader.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                let mut out = output.lock().unwrap_or_else(|e| e.into_inner());
                                out.append(&buf[..n]);
                                let mut up = updater.lock().unwrap_or_else(|e| e.into_inner());
                                if up.mark_dirty() {
                                    up.emit(&mut out);
                                } else {
                                    let _ = delay_tx.send(());
                                }
                            }
                        }
                    }
                })
            }
            let h1 = pump(stdout, output.clone(), updater.clone(), delay_tx.clone());
            let h2 = pump(stderr, output.clone(), updater.clone(), delay_tx.clone());
            drop(delay_tx);

            // Throttle timer task: whenever a deferred update is requested,
            // wait out the window then emit.
            let timer = {
                let output = output.clone();
                let updater = updater.clone();
                tokio::spawn(async move {
                    while delay_rx.recv().await.is_some() {
                        let wait = {
                            let up = updater.lock().unwrap_or_else(|e| e.into_inner());
                            up.last_update_at
                                .map(|t| Duration::from_millis(BASH_UPDATE_THROTTLE_MS).saturating_sub(t.elapsed()))
                                .unwrap_or(Duration::ZERO)
                        };
                        tokio::time::sleep(wait).await;
                        // Drain any requests that piled up during the wait.
                        while delay_rx.try_recv().is_ok() {}
                        let mut out = output.lock().unwrap_or_else(|e| e.into_inner());
                        let mut up = updater.lock().unwrap_or_else(|e| e.into_inner());
                        up.emit(&mut out);
                    }
                })
            };

            let outcome = {
                let wait = child.wait();
                tokio::pin!(wait);
                let abort = async {
                    match signal {
                        Some(s) => s.cancelled().await,
                        None => std::future::pending::<()>().await,
                    }
                };
                let timeout = async {
                    match timeout_secs {
                        Some(t) => tokio::time::sleep(Duration::from_secs(t)).await,
                        None => std::future::pending::<()>().await,
                    }
                };
                tokio::select! {
                    r = &mut wait => ExecOutcome::Exited(r.ok().and_then(|s| s.code())),
                    _ = abort => { kill_process_group(pid); let _ = wait.await; ExecOutcome::Aborted }
                    _ = timeout => { kill_process_group(pid); let _ = wait.await; ExecOutcome::TimedOut(timeout_secs.unwrap_or(0)) }
                }
            };
            guard.0 = None;

            drain_pipes([h1, h2], PIPE_DRAIN_GRACE).await;
            timer.abort();
            let (snapshot, last_line_bytes) = {
                let mut out = output.lock().unwrap_or_else(|e| e.into_inner());
                out.finish();
                let mut up = updater.lock().unwrap_or_else(|e| e.into_inner());
                up.emit(&mut out);
                let snap = out.snapshot(true);
                out.close_temp_file();
                (snap, out.last_line_bytes())
            };

            match outcome {
                ExecOutcome::Aborted => {
                    let (text, _) = format_output(&snapshot, last_line_bytes, "");
                    Err(append_status(&text, "Command aborted"))
                }
                ExecOutcome::TimedOut(secs) => {
                    let (text, _) = format_output(&snapshot, last_line_bytes, "");
                    Err(append_status(&text, &format!("Command timed out after {secs} seconds")))
                }
                ExecOutcome::Exited(code) => {
                    let (text, details) = format_output(&snapshot, last_line_bytes, "(no output)");
                    match code {
                        None => Err(append_status(&text, "Command terminated without an exit code")),
                        Some(0) => Ok(AgentToolResult::text(text).with_details(details)),
                        Some(c) => Err(append_status(&text, &format!("Command exited with code {c}"))),
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop() -> AgentToolUpdateCallback {
        Arc::new(|_| {})
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn returns_when_a_background_program_keeps_the_output_open() {
        // The subshell inherits stdout and outlives bash by 30s.
        let tool = BashTool::new(std::env::temp_dir());
        let started = Instant::now();
        let r = tool.execute("1", json!({"command": "(sleep 30) & echo hi"}), None, noop()).await.unwrap();
        assert!(r.text_content().contains("hi"));
        assert!(started.elapsed() < Duration::from_secs(10), "waited {:?}", started.elapsed());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_and_reports_exit_codes() {
        let tool = BashTool::new(std::env::temp_dir());
        let r = tool.execute("1", json!({"command": "echo hi; echo err 1>&2"}), None, noop()).await.unwrap();
        let text = r.text_content();
        assert!(text.contains("hi") && text.contains("err"), "{text}");
        let r = tool.execute("2", json!({"command": "true"}), None, noop()).await.unwrap();
        assert_eq!(r.text_content(), "(no output)");
        let err = tool.execute("3", json!({"command": "echo boom; exit 3"}), None, noop()).await.unwrap_err();
        // Untruncated output keeps its trailing newline (pi parity).
        assert_eq!(err, "boom\n\n\nCommand exited with code 3");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn timeout_and_abort_kill_the_group() {
        let tool = BashTool::new(std::env::temp_dir());
        let start = Instant::now();
        let err = tool.execute("1", json!({"command": "sleep 5", "timeout": 1}), None, noop()).await.unwrap_err();
        assert_eq!(err, "Command timed out after 1 seconds");
        assert!(start.elapsed() < Duration::from_secs(4));

        let signal = AbortSignal::new();
        let s2 = signal.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            s2.abort();
        });
        let err = tool.execute("2", json!({"command": "echo partial; sleep 5"}), Some(&signal), noop()).await.unwrap_err();
        assert_eq!(err, "partial\n\n\nCommand aborted");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_the_run_kills_grandchildren() {
        // Stop aborts the turn task, which drops this future mid-command.
        let pidfile = std::env::temp_dir().join(format!("zwork-bash-drop-{}", std::process::id()));
        let tool = BashTool::new(std::env::temp_dir());
        let cmd = format!("sleep 30 & echo $! > {}; wait", pidfile.display());
        let _ = tokio::time::timeout(Duration::from_millis(500), tool.execute("1", json!({"command": cmd}), None, noop())).await;
        let pid: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        let _ = std::fs::remove_file(&pidfile);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let alive = nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok() && !is_zombie(pid);
        assert!(!alive, "grandchild {pid} survived the dropped run");
    }

    /// A killed process whose new parent (often PID 1 in a container) hasn't
    /// reaped it yet still answers `kill(pid, 0)`, but it isn't running.
    #[cfg(unix)]
    fn is_zombie(pid: i32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| stat.rsplit(')').next().map(|rest| rest.trim_start().starts_with('Z')))
            .unwrap_or(false)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn streams_updates() {
        let tool = BashTool::new(std::env::temp_dir());
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let s = seen.clone();
        let cb: AgentToolUpdateCallback = Arc::new(move |r| s.lock().unwrap().push(r.text_content()));
        tool.execute("1", json!({"command": "echo a; sleep 0.3; echo b"}), None, cb).await.unwrap();
        let seen = seen.lock().unwrap();
        assert!(seen.iter().any(|t| t == "a\n" || t == "a"), "{seen:?}");
        assert!(seen.last().unwrap().contains("b"));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn runs_powershell() {
        let tool = BashTool::new(std::env::temp_dir());
        // Quotes and non-ASCII survive the base64 round trip.
        let r = tool.execute("1", json!({"command": "Write-Output \"héllo 'quoted'\""}), None, noop()).await.unwrap();
        assert!(r.text_content().contains("héllo 'quoted'"), "{}", r.text_content());
        let err = tool.execute("2", json!({"command": "Write-Output boom; exit 3"}), None, noop()).await.unwrap_err();
        assert!(err.starts_with("boom") && err.ends_with("Command exited with code 3"), "{err}");
        let err = tool.execute("2b", json!({"command": "Write-Error nope; exit 1"}), None, noop()).await.unwrap_err();
        assert!(err.contains("nope") && !err.contains("CLIXML"), "{err}");
        let start = Instant::now();
        let err = tool.execute("3", json!({"command": "Start-Sleep 5", "timeout": 1}), None, noop()).await.unwrap_err();
        assert_eq!(err, "Command timed out after 1 seconds");
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}
