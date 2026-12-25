//! Direct connections to the tools people already pay for.
//!
//! Like T3 Code, zWork can drive the official local CLIs the user is already
//! signed in to (Claude Code, Codex) instead of asking for another key, and it
//! can pick up an OpenCode Go / Zen sign-in from OpenCode's own credential
//! store for OpenCode's hosted models. Credentials stay in each tool's own
//! storage; Claude and Codex are driven through their CLIs, never by lifting
//! their session tokens into zWork's own HTTP calls.

use std::path::PathBuf;
use std::process::Stdio;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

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

async fn send_delta(tx: &mpsc::Sender<Value>, text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    tx.send(json!({ "type": "delta", "text": text })).await.is_ok()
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
) -> ReceiverStream<Value> {
    let (tx, rx) = mpsc::channel::<Value>(256);
    tokio::spawn(async move {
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

        let prompt = build_prompt(&chat, &user_message);
        let cwd = if project_id.is_empty() {
            crate::paths::workspace_root()
        } else {
            crate::server::project_folder(&project_id).unwrap_or_else(crate::paths::workspace_root)
        };
        let result = if model_id == CLAUDE_ID {
            run_cli_turn(&tx, true, &prompt, &cwd).await
        } else {
            run_cli_turn(&tx, false, &prompt, &cwd).await
        };
        let (full_text, usage, error) = result;
        if let Some(a) = &assistant {
            let saved = if full_text.is_empty() && error.is_some() {
                full_text.clone()
            } else {
                full_text.clone()
            };
            crate::chatstore::update_message(&chat.id, &a.id, Some(json!(saved)), None);
        }
        if let Some(u) = usage {
            let _ = tx.send(u).await;
        }
        if let Some(err) = error {
            if full_text.trim().is_empty() {
                let _ = tx.send(json!({ "type": "error", "text": err })).await;
            } else {
                let _ = send_delta(&tx, &format!("\n\n_{err}_")).await;
            }
        }
        let _ = tx.send(json!({ "type": "done" })).await;
        let _ = tx.send(json!({ "type": "end" })).await;
    });
    ReceiverStream::new(rx)
}

async fn run_cli_turn(
    tx: &mpsc::Sender<Value>,
    claude: bool,
    prompt: &str,
    cwd: &std::path::Path,
) -> (String, Option<Value>, Option<String>) {
    let exe_name = if claude { "claude" } else { "codex" };
    let Some(exe) = find_exe(exe_name) else {
        return (
            String::new(),
            None,
            Some(format!("{} isn't installed on this computer. Install it and sign in, then try again.", if claude { "Claude Code" } else { "Codex" })),
        );
    };
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if claude {
        cmd.args(["-p", "--output-format", "stream-json", "--include-partial-messages", "--verbose"]);
    } else {
        cmd.args(["exec", "--json", "--skip-git-repo-check", "-"]);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (String::new(), None, Some(format!("Couldn't start {exe_name}: {e}"))),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => return (String::new(), None, Some(format!("{exe_name} produced no output."))),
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
    let mut full = String::new();
    let mut usage: Option<Value> = None;
    let mut error: Option<String> = None;
    let mut disconnected = false;
    while let Ok(Some(line)) = reader.next_line().await {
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
                                if !t.is_empty() {
                                    full.push_str(t);
                                    if !send_delta(tx, t).await {
                                        disconnected = true;
                                        break;
                                    }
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
                    if full.is_empty() {
                        if let Some(t) = ev.get("result").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                            full.push_str(t);
                            if !send_delta(tx, t).await {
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
                                let sep = if full.is_empty() { "" } else { "\n\n" };
                                full.push_str(sep);
                                full.push_str(t);
                                if !send_delta(tx, &format!("{sep}{t}")).await {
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
        let _ = child.kill().await;
        return (full, usage, None);
    }
    let status = child.wait().await;
    if error.is_none() {
        if let Ok(st) = status {
            if !st.success() {
                let err = stderr_buf.lock().ok().map(|g| g.trim().to_string()).unwrap_or_default();
                let tail: String = err.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" ");
                error = Some(if tail.is_empty() {
                    format!("{exe_name} exited with {}", st.code().unwrap_or(-1))
                } else {
                    format!("{exe_name}: {tail}")
                });
            }
        }
    }
    if full.trim().is_empty() && error.is_none() {
        error = Some(format!("{exe_name} didn't return any text."));
    }
    (full, usage, error)
}
