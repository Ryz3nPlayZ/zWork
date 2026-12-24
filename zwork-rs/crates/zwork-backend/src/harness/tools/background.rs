//! Background shells for the `bash` tool: `bash(run_in_background: true)`
//! starts a long-running process (dev server, watcher, build) and returns a
//! shell id at once. `bash_output` reads new output since the last read and
//! `kill_shell` stops the whole process tree.
//!
//! The registry is process-wide so a server started in one turn keeps running
//! for the next turn of the same chat. Output is a bounded byte ring: when a
//! noisy process outruns the reader the oldest unread bytes are skipped (with
//! a note) so the model always sees the latest output.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::process::Child;
use tokio::sync::Notify;

use crate::harness::agent_types::{AgentTool, AgentToolResult, AgentToolUpdateCallback, ToolFuture};
use crate::harness::types::AbortSignal;

use super::bash::kill_process_group;

/// Bytes kept per shell. A dev server logging megabytes still leaves the tail.
const MAX_BUFFER_BYTES: usize = 256 * 1024;
/// Most output returned by one `bash_output` call.
const MAX_RETURN_BYTES: usize = 48 * 1024;
/// How long to keep reading pipes after the shell itself has exited.
const PIPE_DRAIN_GRACE: Duration = Duration::from_secs(2);
/// Finished shells kept for a final `bash_output`; older ones are dropped.
const MAX_SHELLS: usize = 48;

struct State {
    command: String,
    pid: u32,
    /// Rolling tail of all output bytes.
    buffer: Vec<u8>,
    /// Bytes already dropped from the front of `buffer`.
    trimmed: usize,
    /// Absolute offset of the next unread byte in the logical stream.
    read_pos: usize,
    /// Unread bytes that were dropped before anyone read them.
    lost: usize,
    finished: bool,
    exit_code: Option<i32>,
    killed: bool,
}

pub struct BackgroundShell {
    id: String,
    /// The chat that started it; no other chat can read or stop it.
    owner: String,
    state: Mutex<State>,
    notify: Notify,
}

impl BackgroundShell {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn append(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        {
            let mut s = self.lock();
            s.buffer.extend_from_slice(bytes);
            if s.buffer.len() > MAX_BUFFER_BYTES {
                let drop_n = s.buffer.len() - MAX_BUFFER_BYTES;
                s.buffer.drain(..drop_n);
                s.trimmed += drop_n;
                // Anything still unread that fell off the front is gone.
                if s.read_pos < s.trimmed {
                    s.lost += s.trimmed - s.read_pos;
                    s.read_pos = s.trimmed;
                }
            }
        }
        self.notify.notify_waiters();
    }

    fn finish(&self, exit_code: Option<i32>) {
        {
            let mut s = self.lock();
            s.finished = true;
            s.exit_code = exit_code;
        }
        self.notify.notify_waiters();
    }

    fn end_offset(s: &State) -> usize {
        s.trimmed + s.buffer.len()
    }

    fn snapshot_status(&self) -> Value {
        let s = self.lock();
        json!({
            "shell_id": self.id,
            "pid": s.pid,
            "running": !s.finished,
            "exit_code": s.exit_code,
            "killed": s.killed,
        })
    }
}

fn registry() -> &'static Mutex<HashMap<String, Arc<BackgroundShell>>> {
    static SHELLS: OnceLock<Mutex<HashMap<String, Arc<BackgroundShell>>>> = OnceLock::new();
    SHELLS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("sh_{}", NEXT.fetch_add(1, Ordering::SeqCst))
}

fn truncate_gracefully(list: &mut HashMap<String, Arc<BackgroundShell>>) {
    if list.len() < MAX_SHELLS {
        return;
    }
    // Drop finished shells first (oldest id first), never a running one.
    let mut finished: Vec<(u64, String)> = list
        .iter()
        .filter(|(_, s)| s.lock().finished)
        .map(|(id, _)| (id.trim_start_matches("sh_").parse::<u64>().unwrap_or(0), id.clone()))
        .collect();
    finished.sort();
    for (_, id) in finished {
        if list.len() < MAX_SHELLS {
            break;
        }
        list.remove(&id);
    }
}

/// Register a spawned process as a background shell and begin pumping its
/// output. Returns the shell id.
pub fn start(owner: &str, command: &str, mut child: Child) -> String {
    let id = next_id();
    let pid = child.id().unwrap_or(0);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let shell = Arc::new(BackgroundShell {
        id: id.clone(),
        owner: owner.to_string(),
        state: Mutex::new(State {
            command: command.to_string(),
            pid,
            buffer: Vec::new(),
            trimmed: 0,
            read_pos: 0,
            lost: 0,
            finished: false,
            exit_code: None,
            killed: false,
        }),
        notify: Notify::new(),
    });

    {
        let mut list = registry().lock().unwrap_or_else(|e| e.into_inner());
        truncate_gracefully(&mut list);
        list.insert(id.clone(), shell.clone());
    }

    fn pump<R: AsyncReadExt + Unpin + Send + 'static>(reader: Option<R>, shell: Arc<BackgroundShell>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let Some(mut reader) = reader else { return };
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => shell.append(&buf[..n]),
                }
            }
        })
    }
    let h1 = pump(stdout, shell.clone());
    let h2 = pump(stderr, shell.clone());

    tokio::spawn(async move {
        let code = match child.wait().await {
            Ok(status) => status.code(),
            Err(_) => None,
        };
        let _ = tokio::time::timeout(PIPE_DRAIN_GRACE, async {
            let _ = h1.await;
            let _ = h2.await;
        })
        .await;
        shell.finish(code);
    });

    id
}

fn lookup(owner: &str, shell_id: &str) -> Result<Arc<BackgroundShell>, String> {
    let list = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(shell) = list.get(shell_id.trim()).filter(|s| s.owner == owner) {
        return Ok(shell.clone());
    }
    let mut known: Vec<String> = list
        .values()
        .filter(|s| s.owner == owner)
        .map(|s| {
            let st = s.lock();
            if st.finished {
                format!("{} (exited)", s.id)
            } else {
                format!("{} (running)", s.id)
            }
        })
        .collect();
    known.sort();
    let hint = if known.is_empty() {
        "No background shells have been started.".to_string()
    } else {
        format!("Known shells: {}.", known.join(", "))
    };
    Err(format!("Unknown shell id '{shell_id}'. {hint}"))
}

struct Chunk {
    text: String,
    skipped: usize,
    finished: bool,
    exit_code: Option<i32>,
    killed: bool,
}

/// Wait up to `wait` for new output, then return everything unread (or the
/// newest bytes when more than one call's worth piled up).
async fn read_chunk(shell: &BackgroundShell, wait: Duration) -> Chunk {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        // Register interest before checking so a concurrent append can't be missed.
        let notified = shell.notify.notified();
        tokio::pin!(notified);
        {
            let mut s = shell.lock();
            let end = BackgroundShell::end_offset(&s);
            if s.read_pos < end {
                let unread = end - s.read_pos;
                let mut skipped = s.lost;
                s.lost = 0;
                let start = if unread > MAX_RETURN_BYTES {
                    let skip = unread - MAX_RETURN_BYTES;
                    skipped += skip;
                    s.read_pos + skip
                } else {
                    s.read_pos
                };
                let from = start.saturating_sub(s.trimmed);
                let bytes = &s.buffer[from..];
                let text = String::from_utf8_lossy(bytes).into_owned();
                s.read_pos = end;
                return Chunk {
                    text,
                    skipped,
                    finished: s.finished,
                    exit_code: s.exit_code,
                    killed: s.killed,
                };
            }
            if s.finished {
                return Chunk {
                    text: String::new(),
                    skipped: s.lost,
                    finished: true,
                    exit_code: s.exit_code,
                    killed: s.killed,
                };
            }
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            let s = shell.lock();
            return Chunk {
                text: String::new(),
                skipped: 0,
                finished: s.finished,
                exit_code: s.exit_code,
                killed: s.killed,
            };
        }
        let _ = tokio::time::timeout_at(deadline, notified).await;
    }
}

fn status_line(shell_id: &str, finished: bool, exit_code: Option<i32>, killed: bool) -> String {
    if !finished {
        format!("[shell {shell_id} is still running. Read more with bash_output, or stop it with kill_shell.]")
    } else if killed {
        format!("[shell {shell_id} was stopped]")
    } else if let Some(code) = exit_code {
        format!("[shell {shell_id} exited with code {code}]")
    } else {
        format!("[shell {shell_id} ended without an exit code]")
    }
}

// ---------------------------------------------------------------------------
// bash_output
// ---------------------------------------------------------------------------

pub struct BashOutputTool {
    pub owner: String,
}

#[derive(serde::Deserialize)]
struct BashOutputArgs {
    #[serde(alias = "shellId", alias = "id")]
    shell_id: String,
    #[serde(default, alias = "waitMs", alias = "timeout")]
    wait_ms: Option<f64>,
}

impl AgentTool for BashOutputTool {
    fn name(&self) -> &str {
        "bash_output"
    }
    fn description(&self) -> &str {
        "Read new output from a background shell started by bash with run_in_background. Returns only output since the last read, plus whether the shell is still running and its exit code once it exits. Pass wait_ms to wait up to that many milliseconds for new output (e.g. 5000 while a build runs)."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "shell_id": { "type": "string", "description": "Shell id returned by bash with run_in_background (e.g. sh_1)" },
                "wait_ms": { "type": "number", "description": "Optional: wait up to this many milliseconds for new output before returning (0-30000, default 0)" }
            },
            "required": ["shell_id"]
        })
    }
    fn prompt_snippet(&self) -> Option<&str> {
        Some("Read new output from a background shell and check whether it is still running")
    }
    fn execute<'a>(&'a self, _id: &'a str, params: Value, signal: Option<&'a AbortSignal>, _on_update: AgentToolUpdateCallback) -> ToolFuture<'a> {
        Box::pin(async move {
            let args: BashOutputArgs = serde_json::from_value(params).map_err(|e| format!("Invalid bash_output arguments: {e}"))?;
            let shell = lookup(&self.owner, &args.shell_id)?;
            let wait = Duration::from_millis(args.wait_ms.unwrap_or(0.0).clamp(0.0, 30_000.0) as u64);
            let signal = signal.cloned();
            let chunk = tokio::select! {
                c = read_chunk(&shell, wait) => c,
                _ = async {
                    match &signal {
                        Some(s) => s.cancelled().await,
                        None => std::future::pending::<()>().await,
                    }
                } => return Err("Operation aborted".into()),
            };
            let mut text = String::new();
            if chunk.skipped > 0 {
                text.push_str(&format!("[{} bytes of earlier output skipped]\n", chunk.skipped));
            }
            if chunk.text.is_empty() {
                text.push_str("(no new output)\n\n");
            } else {
                text.push_str(chunk.text.trim_end_matches(['\r', '\n']));
                text.push_str("\n\n");
            }
            text.push_str(&status_line(&shell.id, chunk.finished, chunk.exit_code, chunk.killed));
            let mut details = shell.snapshot_status();
            if let Some(obj) = details.as_object_mut() {
                obj.insert("finished".into(), json!(chunk.finished));
            }
            Ok(AgentToolResult::text(text).with_details(details))
        })
    }
}

// ---------------------------------------------------------------------------
// kill_shell
// ---------------------------------------------------------------------------

pub struct KillShellTool {
    pub owner: String,
}

#[derive(serde::Deserialize)]
struct KillShellArgs {
    #[serde(alias = "shellId", alias = "id")]
    shell_id: String,
}

impl AgentTool for KillShellTool {
    fn name(&self) -> &str {
        "kill_shell"
    }
    fn description(&self) -> &str {
        "Stop a background shell started by bash with run_in_background. Kills the shell and every process it started (e.g. a dev server). Output produced so far stays readable with bash_output."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "shell_id": { "type": "string", "description": "Shell id returned by bash with run_in_background (e.g. sh_1)" }
            },
            "required": ["shell_id"]
        })
    }
    fn prompt_snippet(&self) -> Option<&str> {
        Some("Stop a background shell and the processes it started")
    }
    fn execute<'a>(&'a self, _id: &'a str, params: Value, _signal: Option<&'a AbortSignal>, _on_update: AgentToolUpdateCallback) -> ToolFuture<'a> {
        Box::pin(async move {
            let args: KillShellArgs = serde_json::from_value(params).map_err(|e| format!("Invalid kill_shell arguments: {e}"))?;
            let shell = lookup(&self.owner, &args.shell_id)?;
            let (finished, code, pid) = {
                let mut s = shell.lock();
                if s.finished {
                    (true, s.exit_code, s.pid)
                } else {
                    s.killed = true;
                    (false, None, s.pid)
                }
            };
            if finished {
                let how = match code {
                    Some(c) => format!("already exited with code {c}"),
                    None => "already ended".to_string(),
                };
                return Ok(AgentToolResult::text(format!("Shell {} {how}.", shell.id)).with_details(shell.snapshot_status()));
            }
            kill_process_group(pid);
            // Give the monitor task a moment to reap the process and drain pipes.
            let _ = tokio::time::timeout(Duration::from_millis(800), async {
                loop {
                    if shell.lock().finished {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            })
            .await;
            Ok(AgentToolResult::text(format!("Stopped background shell {}.", shell.id)).with_details(shell.snapshot_status()))
        })
    }
}

/// Stop every background shell. Called when the backend shuts down.
pub fn kill_all() {
    let shells: Vec<Arc<BackgroundShell>> = registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    for shell in shells {
        let (finished, pid) = {
            let mut s = shell.lock();
            s.killed = true;
            (s.finished, s.pid)
        };
        if !finished && pid != 0 {
            kill_process_group(pid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::agent_types::AgentToolUpdateCallback;
    use std::sync::Arc;

    fn noop() -> AgentToolUpdateCallback {
        Arc::new(|_| {})
    }

    #[tokio::test]
    async fn background_shell_streams_output_then_exits() {
        let dir = std::env::temp_dir();
        let bash = super::super::bash::BashTool::new(&dir).with_background("chat");
        let cmd = if cfg!(windows) { "Write-Output one; Start-Sleep -Milliseconds 300; Write-Output two" } else { "echo one; sleep 0.3; echo two" };
        let r = bash
            .execute("1", json!({ "command": cmd, "run_in_background": true }), None, noop())
            .await
            .unwrap();
        let id = r.details["shell_id"].as_str().unwrap().to_string();
        assert!(r.text_content().contains(&id), "{}", r.text_content());

        let out = BashOutputTool { owner: "chat".into() };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
        let mut collected = String::new();
        let mut last;
        loop {
            last = out
                .execute("2", json!({ "shell_id": id, "wait_ms": 400 }), None, noop())
                .await
                .unwrap()
                .text_content();
            collected.push_str(&last);
            if last.contains("exited with code 0") || tokio::time::Instant::now() > deadline {
                break;
            }
        }
        assert!(collected.contains("one"), "{collected}");
        assert!(collected.contains("two"), "{collected}");
        assert!(last.contains("exited with code 0"), "{last}");
        assert!(!last.contains("still running"), "{last}");

        // Nothing new the second time.
        let second = out
            .execute("3", json!({ "shell_id": id }), None, noop())
            .await
            .unwrap()
            .text_content();
        assert!(second.contains("(no new output)"), "{second}");

        let unknown = out.execute("4", json!({ "shell_id": "sh_nope" }), None, noop()).await.unwrap_err();
        assert!(unknown.contains("Unknown shell id"), "{unknown}");
    }

    #[tokio::test]
    async fn kill_shell_stops_a_long_running_process() {
        let dir = std::env::temp_dir();
        let bash = super::super::bash::BashTool::new(&dir).with_background("chat");
        let cmd = if cfg!(windows) {
            "Write-Output started; Start-Sleep 30"
        } else {
            "echo started; sleep 30"
        };
        let r = bash.execute("1", json!({ "command": cmd, "run_in_background": true }), None, noop()).await.unwrap();
        let id = r.details["shell_id"].as_str().unwrap().to_string();
        let out = BashOutputTool { owner: "chat".into() };
        let first = out
            .execute("2", json!({ "shell_id": id, "wait_ms": 2000 }), None, noop())
            .await
            .unwrap()
            .text_content();
        assert!(first.contains("started"), "{first}");
        assert!(first.contains("still running"), "{first}");

        // Another chat can't read it, stop it or learn that it exists.
        let other = BashOutputTool { owner: "other chat".into() }.execute("2b", json!({ "shell_id": id }), None, noop()).await.unwrap_err();
        assert!(!other.contains("running"), "{other}");
        assert!(KillShellTool { owner: "other chat".into() }.execute("2c", json!({ "shell_id": id }), None, noop()).await.is_err());

        let started = std::time::Instant::now();
        let killed = KillShellTool { owner: "chat".into() }
            .execute("3", json!({ "shell_id": id }), None, noop())
            .await
            .unwrap()
            .text_content();
        assert!(killed.contains("Stopped background shell"), "{killed}");
        assert!(started.elapsed() < Duration::from_secs(8), "kill took {:?}", started.elapsed());

        let after = out
            .execute("4", json!({ "shell_id": id, "wait_ms": 1000 }), None, noop())
            .await
            .unwrap()
            .text_content();
        assert!(after.contains("was stopped") || after.contains("exited with code"), "{after}");
    }

    #[tokio::test]
    async fn output_buffer_keeps_the_newest_bytes() {
        let shell = Arc::new(BackgroundShell {
            id: "sh_test".into(),
            owner: "chat".into(),
            state: Mutex::new(State {
                command: "noisy".into(),
                pid: 0,
                buffer: Vec::new(),
                trimmed: 0,
                read_pos: 0,
                lost: 0,
                finished: false,
                exit_code: None,
                killed: false,
            }),
            notify: Notify::new(),
        });
        let line = b"0123456789abcdef\n";
        for _ in 0..(MAX_BUFFER_BYTES / line.len() + 50) {
            shell.append(line);
        }
        shell.finish(Some(0));
        let chunk = read_chunk(&shell, Duration::from_millis(10)).await;
        assert!(chunk.skipped > 0, "expected skipped bytes, got {}", chunk.skipped);
        assert!(chunk.text.len() <= MAX_RETURN_BYTES + 1, "returned {}", chunk.text.len());
        assert!(chunk.text.ends_with("0123456789abcdef\n"));
        assert!(chunk.finished);
        assert_eq!(chunk.exit_code, Some(0));
    }

    #[test]
    fn background_tool_registry_roundtrip() {
        let bash: Arc<dyn AgentTool> = Arc::new(super::super::bash::BashTool::new(std::env::temp_dir()).with_background("chat"));
        let props = bash.parameters()["properties"].clone();
        assert!(props.get("run_in_background").is_some(), "{props}");
        let plain = super::super::bash::BashTool::new(std::env::temp_dir());
        assert!(plain.parameters()["properties"].get("run_in_background").is_none());
    }
}
