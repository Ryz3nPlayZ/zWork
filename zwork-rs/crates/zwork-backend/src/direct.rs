//! Direct connections to the tools people already pay for.
//!
//! Like T3 Code, zWork can drive the official local CLIs the user is already
//! signed in to (Claude Code, Codex) instead of asking for another key, and it
//! can pick up an OpenCode Go / Zen sign-in from OpenCode's own credential
//! store for OpenCode's hosted models. Credentials stay in each tool's own
//! storage; Claude and Codex are driven through their CLIs, never by lifting
//! their session tokens into zWork's own HTTP calls.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use crate::harness::privacy_mask::{Mask, Unmasker};
use crate::sync_util::Unpoison;

pub const CLAUDE_ID: &str = "direct:claude";
pub const CODEX_ID: &str = "direct:codex";

pub fn is_cli_model(model_id: &str) -> bool {
    model_id == CLAUDE_ID || model_id == CODEX_ID
}

/// Find a CLI executable on PATH (or in common install spots on Windows).
fn find_exe(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &["exe", "cmd"] } else { &[""] };
    if let Ok(paths) = std::env::var("PATH") {
        for dir in std::env::split_paths(&paths) {
            for ext in exts {
                let cand = if ext.is_empty() {
                    dir.join(name)
                } else {
                    dir.join(format!("{name}.{ext}"))
                };
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    let home = crate::paths::home_dir();
    let user_home = dirs::home_dir().unwrap_or_else(|| home.clone());
    let mut extra: Vec<PathBuf> = Vec::new();
    if name == "claude" {
        extra.push(user_home.join(".local/bin/claude.exe"));
        extra.push(user_home.join(".local/bin/claude"));
    } else if name == "codex" {
        extra.push(user_home.join("AppData/Local/Programs/OpenAI/Codex/bin/codex.exe"));
    } else if name == "opencode" {
        extra.push(user_home.join("AppData/Roaming/npm/node_modules/@opencode/cli/bin/opencode.exe"));
    }
    extra.into_iter().find(|p| p.is_file())
}

fn read_json(path: &PathBuf) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn nonempty(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

/// Claude Code sign-in on this computer (its own credential file — presence only).
pub fn claude_installed() -> bool {
    find_exe("claude").is_some()
}

pub fn claude_connected() -> bool {
    if !claude_installed() {
        return false;
    }
    let Some(home) = dirs::home_dir() else { return false };
    let creds = home.join(".claude").join(".credentials.json");
    if let Some(v) = read_json(&creds) {
        if let Some(oauth) = v.get("claudeAiOauth") {
            if nonempty(oauth.get("accessToken")) || nonempty(oauth.get("refreshToken")) {
                return true;
            }
        }
    }
    if let Some(v) = read_json(&home.join(".claude.json")) {
        if v.get("oauthAccount").is_some() {
            return true;
        }
    }
    false
}

/// Codex CLI sign-in on this computer.
pub fn codex_installed() -> bool {
    find_exe("codex").is_some()
}

pub fn codex_connected() -> bool {
    if !codex_installed() {
        return false;
    }
    let Some(home) = dirs::home_dir() else { return false };
    let Some(v) = read_json(&home.join(".codex").join("auth.json")) else { return false };
    if nonempty(v.get("OPENAI_API_KEY")) {
        return true;
    }
    v.get("tokens").is_some_and(|t| nonempty(t.get("access_token")) || nonempty(t.get("refresh_token")) || nonempty(t.get("id_token")))
}

/// OpenCode's own credential store (`~/.local/share/opencode/auth.json`).
/// Only API-key style entries are used; returns (provider id, key).
fn opencode_store_key() -> Option<(String, String)> {
    let home = dirs::home_dir()?;
    let path = home.join(".local").join("share").join("opencode").join("auth.json");
    let v = read_json(&path)?;
    for pid in ["opencode-go", "opencode"] {
        if let Some(entry) = v.get(pid) {
            // Tolerate { type: "api", key: "..." } and plain { key: "..." }.
            if let Some(k) = entry.get("key").and_then(Value::as_str).map(str::trim).filter(|k| !k.is_empty()) {
                return Some((pid.to_string(), k.to_string()));
            }
        }
    }
    None
}

/// API key fallback for the OpenCode providers when not set in Settings/env.
pub fn catalog_key(credential: &str) -> Option<String> {
    if credential == "opencode-go" || credential == "opencode" {
        return opencode_store_key().and_then(|(pid, key)| (pid == credential).then_some(key));
    }
    None
}

pub fn opencode_connected() -> bool {
    opencode_store_key().is_some() || std::env::var("OPENCODE_API_KEY").ok().is_some_and(|k| !k.trim().is_empty())
}

pub fn opencode_credential() -> Option<&'static str> {
    if opencode_store_key().is_some_and(|(pid, _)| pid == "opencode-go") {
        Some("opencode-go")
    } else if opencode_store_key().is_some_and(|(pid, _)| pid == "opencode") {
        Some("opencode")
    } else if std::env::var("OPENCODE_API_KEY").ok().is_some_and(|k| !k.trim().is_empty()) {
        Some("opencode-go")
    } else {
        None
    }
}

pub fn status() -> Value {
    let opencode_models = opencode_credential()
        .and_then(|cred| crate::harness::providers::catalog::global().provider(cred).map(|p| p.models.len()))
        .unwrap_or(0);
    json!({
        "claude": {
            "label": "Claude Code",
            "installed": claude_installed(),
            "connected": claude_connected(),
            "hint": "claude auth login",
            "model": CLAUDE_ID,
        },
        "codex": {
            "label": "Codex",
            "installed": codex_installed(),
            "connected": codex_connected(),
            "hint": "codex login",
            "model": CODEX_ID,
        },
        "opencode": {
            "label": "OpenCode",
            "installed": find_exe("opencode").is_some(),
            "connected": opencode_connected(),
            "hint": "opencode auth login",
            "credentials": opencode_credential(),
            "models": opencode_models,
        },
    })
}

// ---------------------------------------------------------------------------
// Direct CLI chat turns (Claude Code, Codex)
// ---------------------------------------------------------------------------

/// What the person chose in the composer. These programs can't stop and ask
/// from here, so "Plan first" and "Ask before changes" both mean read-only.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Access {
    Plan,
    Ask,
    Full,
}

impl Access {
    pub fn of(plan_mode: bool, auto_approve: bool) -> Self {
        match (plan_mode, auto_approve) {
            (true, _) => Access::Plan,
            (_, true) => Access::Full,
            _ => Access::Ask,
        }
    }
}

/// Flags checked against Claude Code 2.1.354 and Codex 0.179. A version that
/// lacks one refuses to start, which is what we want.
///
/// A project folder's own `.claude` or `.codex` settings are never loaded:
/// they can hold commands ("hooks") that run by themselves, and these programs
/// skip their "do you trust this folder?" question when another app starts
/// them. The person's own connectors in these tools are left out too, since
/// they act outside the read-only limits.
///
/// `hiding`: the person asked zWork to hide keys and card numbers. zWork can
/// hide them in messages but not in what these programs open by themselves, so
/// they get no way to open anything.
fn cli_args(claude: bool, access: Access, hiding: bool) -> Vec<&'static str> {
    if claude {
        let mut a = vec!["-p", "--output-format", "stream-json", "--include-partial-messages", "--verbose"];
        a.extend(["--setting-sources", "user", "--strict-mcp-config", "--permission-mode"]);
        a.push(match access {
            Access::Plan => "plan",
            Access::Ask => "dontAsk",
            Access::Full => "acceptEdits",
        });
        if hiding {
            a.extend(["--tools", ""]);
        } else if access != Access::Full {
            a.extend(["--tools", "Read,Glob,Grep"]);
        }
        return a;
    }
    let mut a = vec!["exec", "--json", "--skip-git-repo-check", "--ignore-user-config", "--sandbox"];
    a.push(if access == Access::Full && !hiding { "workspace-write" } else { "read-only" });
    a.extend(["-c", "approval_policy=never", "-c", "features.apps=false", "-c", "features.plugins=false"]);
    if hiding {
        a.extend(["-c", "features.shell_tool=false", "-c", "web_search=disabled"]);
    }
    a.push("-");
    a
}

/// Said above the composer while the reply runs, so nobody wonders why files
/// didn't change.
fn limits_notice(name: &str, access: Access, hiding: bool) -> Option<String> {
    if hiding {
        return Some(format!(
            "{name} can chat but can't open your files, because \"Hide keys and card numbers\" is on and zWork can't hide what {name} reads by itself. To let it work with files, turn that off in Settings, under Privacy, or pick another model."
        ));
    }
    match access {
        Access::Plan => Some(format!("Plan first is on, so {name} can read files but won't change anything.")),
        Access::Ask => Some(format!(
            "{name} can't stop to ask you from here, so it can only read files. To let it change files, choose Full access or pick another model."
        )),
        Access::Full => None,
    }
}

/// Files attached to a message aren't passed on to these programs.
pub fn files_notice(model_id: &str) -> String {
    let name = if model_id == CLAUDE_ID { "Claude Code" } else { "Codex" };
    format!("{name} didn't get the files you attached. To use them, pick another model and send them again.")
}

/// The same limits, told to the model, so it answers with a plan or the text
/// itself instead of trying and failing.
fn limits_for_model(access: Access, hiding: bool) -> &'static str {
    match (access, hiding) {
        (Access::Plan, true) => "(You can't open or change files or run commands here. Suggest a plan and stop there.)\n\n",
        (_, true) => "(You can't open or change files or run commands here. Answer in the chat. Text like [[secret-1]] or [[card-1]] stands for a value hidden from you: repeat it exactly when you need it.)\n\n",
        (Access::Plan, _) => "(You can read files but not change anything here. Suggest a plan and stop there.)\n\n",
        (Access::Ask, _) => "(You can read files but not change anything here. If a change is needed, show it in the chat.)\n\n",
        (Access::Full, _) => "",
    }
}

/// Chats with a Claude Code or Codex reply running, for `stop_all`.
fn live() -> &'static Mutex<HashSet<String>> {
    static LIVE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    LIVE.get_or_init(Default::default)
}

/// Ends every running reply, saving its text. Called when the app quits, which
/// would otherwise leave these programs running on Mac and Linux.
pub async fn stop_all() {
    let chats: Vec<String> = live().lock_unpoisoned().iter().cloned().collect();
    for id in &chats {
        crate::watchdog::cancel_run(id);
    }
    for _ in 0..30 {
        if live().lock_unpoisoned().is_empty() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Every process started by `pid`, however deep. Both programs start commands
/// in process groups of their own, which a group kill doesn't reach.
#[cfg(unix)]
fn descendants(pid: u32) -> Vec<u32> {
    let Ok(out) = std::process::Command::new("ps").args(["-A", "-o", "pid=", "-o", "ppid="]).output() else {
        return Vec::new();
    };
    let table: Vec<(u32, u32)> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut n = l.split_whitespace().map(|x| x.parse().ok());
            Some((n.next()??, n.next()??))
        })
        .collect();
    let mut found = vec![pid];
    let mut i = 0;
    while i < found.len() {
        let parent = found[i];
        for (child, _) in table.iter().filter(|(_, pp)| *pp == parent) {
            if !found.contains(child) {
                found.push(*child);
            }
        }
        i += 1;
    }
    found.split_off(1)
}

/// Ends the program and everything it started if the turn is dropped (Stop).
struct KillOnDrop(Option<u32>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        use crate::harness::tools::bash::kill_process_group;
        let Some(pid) = self.0.take() else { return };
        #[cfg(unix)]
        let children = descendants(pid);
        kill_process_group(pid);
        #[cfg(unix)]
        children.into_iter().for_each(kill_process_group);
    }
}

/// The reply so far. Dropping it saves the text, so Stop keeps what was written.
struct Reply {
    tx: mpsc::Sender<Value>,
    chat_id: String,
    message_id: String,
    full: String,
    unmask: Option<Unmasker>,
}

impl Reply {
    /// Adds text from the program. False once nobody is listening.
    async fn push(&mut self, text: &str) -> bool {
        let text = match &mut self.unmask {
            Some(u) => u.push(text),
            None => text.to_string(),
        };
        self.add(text).await
    }

    async fn add(&mut self, text: String) -> bool {
        if text.is_empty() {
            return true;
        }
        self.full.push_str(&text);
        self.tx.send(json!({ "type": "delta", "text": text })).await.is_ok()
    }

    async fn finish(&mut self) {
        let rest = self.unmask.as_mut().map(Unmasker::finish).unwrap_or_default();
        self.add(rest).await;
        self.save();
    }

    fn save(&self) {
        crate::chatstore::update_message(&self.chat_id, &self.message_id, Some(json!(self.full)), None);
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(rest) = self.unmask.as_mut().map(Unmasker::finish) {
            self.full.push_str(&rest);
        }
        self.save();
        live().lock_unpoisoned().remove(&self.chat_id);
    }
}

fn build_prompt(chat: &crate::chatstore::Chat, user_message: &str) -> String {
    let rows: Vec<&crate::chatstore::ChatMessage> = chat
        .messages
        .iter()
        .filter(|m| (m.role == "user" || m.role == "assistant") && !crate::chatstore::content_to_text(&m.content).trim().is_empty())
        .collect();
    if rows.len() <= 1 {
        return user_message.to_string();
    }
    let mut out = String::from("Continue the conversation below. Answer the latest user message; keep the context from the earlier turns.\n\n");
    let skip = rows.len().saturating_sub(14);
    for m in rows.iter().skip(skip) {
        let text = crate::chatstore::content_to_text(&m.content);
        let label = if m.role == "user" { "User" } else { "Assistant" };
        out.push_str(label);
        out.push_str(": ");
        out.push_str(text.trim());
        out.push_str("\n\n");
    }
    out.push_str("Reply as the assistant to the latest User message. Do not imitate the transcript formatting.\n");
    out
}

/// Runs one direct CLI turn and returns zWork SSE events as JSON values.
pub fn stream_turn(
    chat_id: String,
    model_id: String,
    user_message: String,
    project_id: String,
    heads: Vec<Value>,
    access: Access,
    has_files: bool,
) -> ReceiverStream<Value> {
    let exe = find_exe(if model_id == CLAUDE_ID { "claude" } else { "codex" });
    stream_turn_with(exe, crate::harness::privacy_mask::enabled(), chat_id, model_id, user_message, project_id, heads, access, has_files)
}

#[allow(clippy::too_many_arguments)]
fn stream_turn_with(
    exe: Option<PathBuf>,
    hiding: bool,
    chat_id: String,
    model_id: String,
    user_message: String,
    project_id: String,
    heads: Vec<Value>,
    access: Access,
    has_files: bool,
) -> ReceiverStream<Value> {
    let (tx, rx) = mpsc::channel::<Value>(256);
    let run_chat = chat_id.clone();
    // A reply still running in this chat makes way for the new one.
    crate::watchdog::cancel_run(&run_chat);
    let turn = tokio::spawn(async move {
        for h in heads {
            let _ = tx.send(h).await;
        }
        let mut chat = match crate::chatstore::get(&chat_id) {
            Some(c) => c,
            None => crate::chatstore::create("New chat", &model_id, &project_id),
        };
        let is_dup = chat
            .messages
            .last()
            .is_some_and(|m| m.role == "user" && crate::chatstore::content_to_text(&m.content) == user_message);
        let mut user_id = String::new();
        if !is_dup && !user_message.is_empty() {
            if let Some(m) = crate::chatstore::append_message(&chat.id, "user", json!(user_message)) {
                user_id = m.id;
            }
            if let Some(refreshed) = crate::chatstore::get(&chat.id) {
                chat = refreshed;
            }
        }
        let _ = tx
            .send(json!({ "type": "chat", "id": chat.id, "title": chat.title, "crew_id": chat.crew_id }))
            .await;
        let assistant = crate::chatstore::append_message(&chat.id, "assistant", json!(""));
        let assistant_id = assistant.as_ref().map(|m| m.id.clone()).unwrap_or_default();
        let _ = tx
            .send(json!({ "type": "message_ids", "user": user_id, "assistant": assistant_id }))
            .await;
        let provider = if model_id == CLAUDE_ID { "Claude Code" } else { "Codex" };
        let _ = tx
            .send(json!({
                "type": "meta",
                "provider": provider,
                "resolved_model": if model_id == CLAUDE_ID { "claude" } else { "codex" },
                "upstream_provider": if model_id == CLAUDE_ID { "anthropic" } else { "openai" },
            }))
            .await;

        // One notice: the app shows only the latest.
        let notices: Vec<String> =
            has_files.then(|| files_notice(&model_id)).into_iter().chain(limits_notice(provider, access, hiding)).collect();
        if !notices.is_empty() {
            let _ = tx.send(json!({ "type": "notice", "text": notices.join(" ") })).await;
        }

        let mut prompt = format!("{}{}", limits_for_model(access, hiding), build_prompt(&chat, &user_message));
        let mut cwd = if project_id.is_empty() {
            crate::paths::workspace_root()
        } else {
            crate::server::project_folder(&project_id).unwrap_or_else(crate::paths::workspace_root)
        };
        let mut unmask = None;
        if hiding {
            let mut mask = Mask::new(None);
            prompt = mask.mask_text(&prompt);
            unmask = Some(Unmasker::new(mask));
            // An empty folder: these programs read notes in the current one by themselves.
            cwd = crate::paths::home_dir().join("chat-only");
            let _ = std::fs::create_dir_all(&cwd);
        }
        live().lock_unpoisoned().insert(chat.id.clone());
        let mut reply = Reply { tx: tx.clone(), chat_id: chat.id.clone(), message_id: assistant_id, full: String::new(), unmask };
        let (usage, error) = match exe {
            Some(exe) => run_cli_turn(&mut reply, &exe, model_id == CLAUDE_ID, &prompt, &cwd, access, hiding).await,
            None => (None, Some(format!("{provider} isn't installed on this computer. Install it and sign in, then try again."))),
        };
        reply.finish().await;
        if let Some(u) = usage {
            let _ = tx.send(u).await;
        }
        if let Some(err) = error {
            if reply.full.trim().is_empty() {
                let _ = tx.send(json!({ "type": "error", "text": err })).await;
            } else {
                let _ = tx.send(json!({ "type": "delta", "text": format!("\n\n_{err}_") })).await;
            }
        }
        drop(reply);
        crate::watchdog::unregister_run(&chat.id);
        let _ = tx.send(json!({ "type": "done" })).await;
        let _ = tx.send(json!({ "type": "end" })).await;
    });
    crate::watchdog::register_run(&run_chat, turn);
    crate::agent::run_state::release_start(&run_chat);
    ReceiverStream::new(rx)
}

async fn run_cli_turn(
    reply: &mut Reply,
    exe: &std::path::Path,
    claude: bool,
    prompt: &str,
    cwd: &std::path::Path,
    access: Access,
    hiding: bool,
) -> (Option<Value>, Option<String>) {
    let exe_name = if claude { "claude" } else { "codex" };
    let name = if claude { "Claude Code" } else { "Codex" };
    let mut cmd = tokio::process::Command::new(exe);
    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd.args(cli_args(claude, access, hiding));
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (None, Some(format!("Couldn't start {name}: {e}"))),
    };
    // Declared after `child`, so it runs first: `taskkill /T` needs the parent alive.
    let mut guard = KillOnDrop(child.id());
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => return (None, Some(format!("{name} produced no output."))),
    };
    let stderr_buf = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    if let Some(stderr) = child.stderr.take() {
        let sb = stderr_buf.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(mut g) = sb.lock() {
                    if g.len() < 8000 {
                        g.push_str(&line);
                        g.push('\n');
                    }
                }
            }
        });
    }
    let mut reader = BufReader::new(stdout).lines();
    let mut usage: Option<Value> = None;
    let mut error: Option<String> = None;
    let mut disconnected = false;
    let listener = reply.tx.clone();
    loop {
        let line = tokio::select! {
            line = reader.next_line() => match line { Ok(Some(l)) => l, _ => break },
            _ = listener.closed() => { disconnected = true; break }
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(ev) = serde_json::from_str::<Value>(line) else { continue };
        if claude {
            match ev.get("type").and_then(Value::as_str).unwrap_or("") {
                "stream_event" => {
                    let inner = ev.get("event").unwrap_or(&Value::Null);
                    if inner.get("type").and_then(Value::as_str) == Some("content_block_delta") {
                        let delta = inner.get("delta").unwrap_or(&Value::Null);
                        if delta.get("type").and_then(Value::as_str) == Some("text_delta") {
                            if let Some(t) = delta.get("text").and_then(Value::as_str) {
                                if !reply.push(t).await {
                                    disconnected = true;
                                    break;
                                }
                            }
                        }
                    }
                }
                "result" => {
                    if ev.get("is_error").and_then(Value::as_bool) == Some(true) {
                        let msg = ev
                            .get("result")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Claude Code returned an error.")
                            .to_string();
                        error = Some(msg);
                    }
                    if reply.full.is_empty() {
                        if let Some(t) = ev.get("result").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                            if !reply.push(t).await {
                                disconnected = true;
                                break;
                            }
                        }
                    }
                    if let Some(u) = ev.get("usage") {
                        let input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0)
                            + u.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0)
                            + u.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0);
                        let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
                        let mut usage_ev = json!({ "type": "usage", "input_tokens": input, "output_tokens": output });
                        if let Some(c) = ev.get("total_cost_usd").and_then(Value::as_f64) {
                            usage_ev["cost_usd"] = json!(c);
                        }
                        usage = Some(usage_ev);
                    }
                }
                _ => {}
            }
        } else {
            match ev.get("type").and_then(Value::as_str).unwrap_or("") {
                "item.completed" => {
                    let item = ev.get("item").unwrap_or(&Value::Null);
                    if item.get("type").and_then(Value::as_str) == Some("agent_message") {
                        if let Some(t) = item.get("text").and_then(Value::as_str) {
                            if !t.is_empty() {
                                let sep = if reply.full.is_empty() { "" } else { "\n\n" };
                                if !reply.push(&format!("{sep}{t}")).await {
                                    disconnected = true;
                                    break;
                                }
                            }
                        }
                    } else if item.get("type").and_then(Value::as_str) == Some("error") {
                        error = item.get("message").and_then(Value::as_str).map(str::to_string);
                    }
                }
                "turn.failed" => {
                    let msg = ev
                        .get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("Codex returned an error.")
                        .to_string();
                    error = Some(msg);
                }
                "turn.completed" => {
                    if let Some(u) = ev.get("usage") {
                        let input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                        let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
                        usage = Some(json!({ "type": "usage", "input_tokens": input, "output_tokens": output }));
                    }
                }
                _ => {}
            }
        }
    }
    if disconnected {
        return (usage, None);
    }
    let status = child.wait().await;
    guard.0 = None;
    if error.is_none() {
        if let Ok(st) = status {
            if !st.success() {
                let err = stderr_buf.lock().ok().map(|g| g.trim().to_string()).unwrap_or_default();
                let tail: String = err.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" ");
                error = Some(if ["unexpected argument", "unknown option", "invalid value", "is invalid"].iter().any(|t| err.contains(t)) {
                    format!("This version of {name} is too old to work with zWork safely. Update it, then try again.")
                } else if tail.is_empty() {
                    format!("{name} exited with {}", st.code().unwrap_or(-1))
                } else {
                    format!("{name}: {tail}")
                });
            }
        }
    }
    if reply.full.trim().is_empty() && error.is_none() {
        error = Some(format!("{name} didn't return any text."));
    }
    (usage, error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_stream::StreamExt;

    #[test]
    fn only_full_access_may_change_files() {
        for claude in [true, false] {
            for access in [Access::Plan, Access::Ask, Access::Full] {
                for hiding in [true, false] {
                    let args = cli_args(claude, access, hiding).join(" ");
                    let may_write = args.contains("acceptEdits") && !args.contains("--tools ") || args.contains("workspace-write");
                    assert_eq!(may_write, access == Access::Full && !hiding, "{args}");
                    // The project folder's own settings stay out.
                    assert!(args.contains("--setting-sources user --strict-mcp-config") || args.contains("--ignore-user-config"));
                    assert!(!args.contains("dangerously"), "{args}");
                }
            }
        }
        assert_eq!(Access::of(true, true), Access::Plan);
        assert_eq!(Access::of(false, false), Access::Ask);
    }

    #[cfg(unix)]
    struct Home(PathBuf, Option<std::ffi::OsString>);
    #[cfg(unix)]
    impl Home {
        /// A throwaway home with a stand-in `claude`.
        fn with_claude(script: &str) -> (Self, PathBuf) {
            use std::os::unix::fs::PermissionsExt;
            let home = std::env::temp_dir().join(format!("zwork-direct-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&home).unwrap();
            let exe = home.join("claude");
            std::fs::write(&exe, format!("#!/bin/bash\ncd '{}'\n{script}", home.display())).unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            let prev = std::env::var_os("ZWORK_HOME");
            std::env::set_var("ZWORK_HOME", &home);
            (Home(home, prev), exe)
        }
    }
    #[cfg(unix)]
    impl Drop for Home {
        fn drop(&mut self) {
            match self.1.take() {
                Some(v) => std::env::set_var("ZWORK_HOME", v),
                None => std::env::remove_var("ZWORK_HOME"),
            }
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    const DELTA: &str = r#"printf '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"%s"}}}\n'"#;

    #[cfg(unix)]
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn card_numbers_stay_here_and_come_back_in_the_reply() {
        let _env = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (home, exe) = Home::with_claude(&format!("cat > prompt.txt; echo \"$@\" > args.txt; {DELTA} 'Card [[ca'; {DELTA} 'rd-1]] noted'\n"));
        let chat = crate::chatstore::create("t", CLAUDE_ID, "");
        let msg = "my card is 4111 1111 1111 1111".to_string();
        let events: Vec<Value> =
            stream_turn_with(Some(exe), true, chat.id.clone(), CLAUDE_ID.into(), msg, String::new(), vec![], Access::Full, false).collect().await;
        let prompt = std::fs::read_to_string(home.0.join("prompt.txt")).unwrap();
        assert!(prompt.contains("my card is [[card-1]]") && !prompt.contains("4111"), "{prompt}");
        let text: String = events.iter().filter(|e| e["type"] == "delta").filter_map(|e| e["text"].as_str()).collect();
        assert_eq!(text, "Card 4111 1111 1111 1111 noted");
        assert!(events.iter().any(|e| e["type"] == "notice"));
        let saved = crate::chatstore::get(&chat.id).unwrap();
        assert_eq!(saved.messages.last().unwrap().content, json!("Card 4111 1111 1111 1111 noted"));
    }

    #[cfg(unix)]
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn attached_files_are_mentioned_and_the_next_message_needs_no_wait() {
        use crate::agent::run_state::claim_start;
        let _env = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_home, exe) = Home::with_claude(&format!("cat > /dev/null; {DELTA} 'Hello'\n"));
        let chat = crate::chatstore::create("t", CLAUDE_ID, "");
        assert!(claim_start(&chat.id));
        let events = stream_turn_with(Some(exe), false, chat.id.clone(), CLAUDE_ID.into(), "read it".into(), String::new(), vec![], Access::Ask, true);
        assert!(claim_start(&chat.id), "a second message can start at once");
        let events: Vec<Value> = events.collect().await;
        let notices: Vec<&str> = events.iter().filter(|e| e["type"] == "notice").filter_map(|e| e["text"].as_str()).collect();
        assert_eq!(notices.len(), 1, "the app shows only the latest");
        assert!(notices[0].contains("didn't get the files") && notices[0].contains("can only read files"), "{notices:?}");
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    #[allow(clippy::await_holding_lock)]
    async fn stop_ends_the_program_and_what_it_started_and_keeps_the_text() {
        let _env = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // The child is in a session of its own, the way both programs run commands.
        let (home, exe) = Home::with_claude(&format!("{DELTA} 'Half a reply'; setsid sleep 300 & sleep 0.2; pgrep -P $$ > pids.txt; echo $$ >> pids.txt; touch ready; sleep 300\n"));
        let chat = crate::chatstore::create("t", CLAUDE_ID, "");
        let mut events = stream_turn_with(Some(exe), false, chat.id.clone(), CLAUDE_ID.into(), "hi".into(), String::new(), vec![], Access::Ask, false);
        while events.next().await.unwrap()["type"] != "delta" {}
        for _ in 0..100 {
            if home.0.join("ready").exists() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let pids: Vec<i32> = std::fs::read_to_string(home.0.join("pids.txt")).unwrap().lines().map(|l| l.parse().unwrap()).collect();
        assert!(pids.len() >= 2, "{pids:?}");
        assert!(crate::watchdog::cancel_run(&chat.id));
        let running = |pid: i32| {
            std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output()
                .is_ok_and(|o| !o.stdout.is_empty() && !o.stdout.starts_with(b"Z"))
        };
        for _ in 0..100 {
            if !pids.iter().any(|p| running(*p)) { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!pids.iter().any(|p| running(*p)), "still running: {pids:?}");
        while events.next().await.is_some() {}
        let saved = crate::chatstore::get(&chat.id).unwrap();
        assert_eq!(saved.messages.last().unwrap().content, json!("Half a reply"));
    }
}
