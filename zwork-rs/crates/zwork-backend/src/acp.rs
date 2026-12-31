//! Other AI apps already on this computer (today: OpenCode), run as they are.
//!
//! zWork starts the app the person set up themselves and talks to it over its
//! input and output with the Agent Client Protocol (agentclientprotocol.com).
//! The app signs in and pays with its own account: zWork never opens, copies
//! or asks for that sign-in. `agent/harness_turn/other_app.rs` turns what the
//! app says into a zWork reply.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::extract::Path as UrlPath;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::connectors::mcp::transport::{launch, Launched, ProcessGuard};
use crate::settings::{self, Settings};

pub const PROVIDER: &str = "other_app";
pub const MODEL_PREFIX: &str = "app:";

/// How long the app may take to start and open a conversation. The first start
/// after an update can be slow.
const SETUP_WAIT: Duration = Duration::from_secs(90);
const LIST_WAIT: Duration = Duration::from_secs(30);
/// How long a stopped app gets to end its own commands before it is closed.
const STOP_WAIT: Duration = Duration::from_secs(2);

pub struct App {
    pub id: &'static str,
    pub name: &'static str,
    program: &'static str,
    /// Arguments that start it as a protocol server.
    args: &'static [&'static str],
    /// Where its own installer puts it, under the home folder.
    own_dir: &'static str,
}

pub const APPS: &[App] =
    &[App { id: "opencode", name: "OpenCode", program: "opencode", args: &["acp"], own_dir: ".opencode/bin" }];

/// Settings → Models: whether zWork may use an app, and with which of its models.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct AppChoice {
    pub on: bool,
    /// Empty: the one the app itself is set to.
    pub model: String,
}

impl App {
    pub fn model_id(&self) -> String {
        format!("{MODEL_PREFIX}{}", self.id)
    }

    /// Where the app is installed, or None.
    pub fn find(&self) -> Option<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let own = dirs::home_dir().map(|h| h.join(self.own_dir));
        find_in(self.program, std::env::split_paths(&path).chain(own))
    }
}

fn find_in(program: &str, dirs: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let names: Vec<String> =
        if cfg!(windows) { ["exe", "cmd"].iter().map(|e| format!("{program}.{e}")).collect() } else { vec![program.to_string()] };
    dirs.flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>()).find(|p| p.is_file())
}

/// The app behind a model id, whether or not it can run right now.
pub fn app_for(model_id: &str) -> Option<&'static App> {
    let id = model_id.strip_prefix(MODEL_PREFIX)?;
    APPS.iter().find(|a| a.id == id)
}

/// An app the person switched on, ready to start.
#[derive(Clone)]
pub struct Ready {
    pub app: &'static App,
    pub program: PathBuf,
    pub model: String,
}

/// Why it can't answer comes back in words for the person.
pub fn ready(app: &'static App, s: &Settings) -> Result<Ready, String> {
    let choice = s.other_apps.get(app.id).cloned().unwrap_or_default();
    if !choice.on {
        return Err(format!("{} is switched off in Settings → Models. Switch it on there, or pick another model.", app.name));
    }
    match app.find() {
        Some(program) => Ok(Ready { app, program, model: choice.model }),
        None => Err(format!("zWork can't find {} on this computer. Install it, or pick another model.", app.name)),
    }
}

/// Entries for the model menu: apps that are switched on and installed.
pub fn menu_entries(s: &Settings) -> Vec<Value> {
    APPS.iter()
        .filter(|a| ready(a, s).is_ok())
        .map(|a| {
            json!({
                "id": a.model_id(),
                "name": a.name,
                "subtitle": format!("Runs on your own {} account", a.name),
                "shape": "openai",
                "credential": PROVIDER,
                "model_id": a.id,
                "configured": true,
                "synthesized": true,
            })
        })
        .collect()
}

/// What OpenCode is told on every start.
///
/// It normally changes files and runs commands without asking; `ask` sends
/// those to zWork, which decides by its own rules (`other_app.rs`). Its rules
/// can still be reordered by the person's own settings, so zWork never relies
/// on `deny` here. Settings inside a project folder are left out: a folder
/// someone else made could otherwise start programs of its own.
fn environment() -> BTreeMap<String, String> {
    let rules = json!({
        "*": "ask",
        "read": "allow", "glob": "allow", "grep": "allow", "list": "allow", "external_directory": "allow",
        "webfetch": "allow", "websearch": "allow", "todowrite": "allow", "skill": "allow",
        "bash": "ask", "edit": "ask",
        "task": "deny", "question": "deny",
    });
    BTreeMap::from([
        ("OPENCODE_PERMISSION".into(), rules.to_string()),
        // After a "no" it carries on and says what it did instead, like zWork does.
        ("OPENCODE_CONFIG_CONTENT".into(), json!({ "experimental": { "continue_loop_on_deny": true } }).to_string()),
        ("OPENCODE_DISABLE_PROJECT_CONFIG".into(), "1".into()),
        ("OPENCODE_DISABLE_AUTOUPDATE".into(), "1".into()),
    ])
}

// ── The conversation with a running app ─────────────────────────────────────

/// One running app. Closing or dropping it ends the program and everything it started.
pub struct Client {
    guard: ProcessGuard,
    name: &'static str,
    out: mpsc::UnboundedSender<Value>,
    inbox: mpsc::UnboundedReceiver<Value>,
    last_id: u64,
}

impl Client {
    /// Start the app in `cwd` and say hello.
    pub async fn start(ready: &Ready, cwd: &str) -> Result<(Client, Value), String> {
        let args: Vec<String> = ready.app.args.iter().map(|a| a.to_string()).collect();
        let name = ready.app.name;
        let launched = launch(&ready.program.to_string_lossy(), &args, &environment(), Some(cwd)).map_err(|e| {
            tracing::warn!("{} did not start: {e}", ready.app.id);
            format!("{name} didn't start. Open it once yourself to check that it works.")
        })?;
        let mut client = Client::over(launched, name);
        let hello = json!({
            "protocolVersion": 1,
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": "zwork", "title": "zWork", "version": env!("CARGO_PKG_VERSION") },
        });
        let about = client.call("initialize", hello).await?;
        Ok((client, about))
    }

    fn over(launched: Launched, name: &'static str) -> Client {
        let Launched { guard, mut stdin, stdout, stderr } = launched;
        let (out, mut lines_out) = mpsc::unbounded_channel::<Value>();
        let (inbox_tx, inbox) = mpsc::unbounded_channel::<Value>();
        // Each task ends by itself: the first when `out` drops, the others when
        // the program closes its side.
        tokio::spawn(async move {
            while let Some(msg) = lines_out.recv().await {
                if stdin.write_all(format!("{msg}\n").as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                // Anything that isn't a message is the program's own chatter.
                let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                if inbox_tx.send(msg).is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            // Read so the program never blocks on it. May hold the person's text: not logged.
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(_)) = lines.next_line().await {}
        });
        Client { guard, name, out, inbox, last_id: 0 }
    }

    /// Send a request without waiting; its answer arrives through [`Self::next`].
    pub fn post(&mut self, method: &str, params: Value) -> u64 {
        self.last_id += 1;
        let _ = self.out.send(json!({ "jsonrpc": "2.0", "id": self.last_id, "method": method, "params": params }));
        self.last_id
    }

    /// Answer a question the app asked us.
    pub fn answer(&self, id: &Value, result: Value) {
        let _ = self.out.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Say no to a request we don't support, so the app doesn't wait for it.
    pub fn refuse(&self, id: &Value) {
        let _ = self.out.send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } }));
    }

    /// The next message, or None once the program has gone.
    pub async fn next(&mut self) -> Option<Value> {
        self.inbox.recv().await
    }

    /// A quick request while no reply is being written; other messages are skipped.
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.post(method, params);
        let name = self.name;
        let wait = async {
            while let Some(msg) = self.next().await {
                match answer_to(&msg, id) {
                    Some(answer) => return answer.map_err(|e| in_plain_words(name, &e)),
                    None if msg.get("method").is_some() => {
                        if let Some(asked) = msg.get("id") {
                            self.refuse(asked);
                        }
                    }
                    None => {}
                }
            }
            Err(gone(name))
        };
        match tokio::time::timeout(SETUP_WAIT, wait).await {
            Ok(done) => done,
            Err(_) => Err(format!("{name} took too long to start. Open it once yourself to check that it works.")),
        }
    }

    /// End a reply the person stopped: the app first gets a moment to end the
    /// commands it is running, then it is closed.
    pub fn stop(mut self, session: &str) {
        let _ = self.out.send(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } }));
        let last = self.last_id;
        tokio::spawn(async move {
            let ended = async {
                while let Some(msg) = self.next().await {
                    if answer_to(&msg, last).is_some() {
                        break;
                    }
                }
            };
            let _ = tokio::time::timeout(STOP_WAIT, ended).await;
            drop(self.guard);
        });
    }
}

/// The answer to request `id`, if `msg` is it.
pub fn answer_to(msg: &Value, id: u64) -> Option<Result<Value, Value>> {
    if msg.get("method").is_some() || msg.get("id").and_then(Value::as_u64) != Some(id) {
        return None;
    }
    Some(match msg.get("error") {
        Some(e) => Err(e.clone()),
        None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
    })
}

pub fn gone(name: &str) -> String {
    format!("{name} closed before it finished. Open it once yourself to check that it works.")
}

/// A protocol error as a sentence for the chat. The app's own words are kept:
/// they are about its account, which zWork knows nothing about.
pub fn in_plain_words(name: &str, error: &Value) -> String {
    // -32000: the protocol's "sign in first".
    if error.get("code").and_then(Value::as_i64) == Some(-32000) {
        return format!("{name} isn't signed in. Open {name}, sign in there, then send your message.");
    }
    let said = error.get("message").and_then(Value::as_str).unwrap_or("").trim();
    let said = said.strip_prefix("Internal error:").unwrap_or(said).trim();
    let said: String = said.chars().take(300).collect();
    if said.is_empty() || said == "Internal error" {
        return format!("{name} couldn't answer. Open it once yourself to check that it works.");
    }
    format!("{name} couldn't answer. It says: {said}")
}

// ── Settings → Models ───────────────────────────────────────────────────────

/// Every app that can be switched on, `direct.rs`'s two included. Only the
/// ones here have a list of models to pick from.
pub fn rows(s: &Settings) -> Vec<Value> {
    APPS.iter()
        .map(|a| {
            let choice = s.other_apps.get(a.id).cloned().unwrap_or_default();
            json!({ "id": a.id, "name": a.name, "installed": a.find().is_some(), "on": choice.on, "model": choice.model, "has_models": true })
        })
        .chain(crate::direct::rows(s))
        .collect()
}

/// `GET /api/other-apps`
pub async fn get_apps() -> impl IntoResponse {
    Json(json!({ "apps": rows(&settings::load()) }))
}

#[derive(Deserialize)]
pub struct AppPatch {
    on: Option<bool>,
    model: Option<String>,
}

fn not_here() -> axum::response::Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "That app isn't on this computer." }))).into_response()
}

/// `PUT /api/other-apps/:id`
pub async fn put_app(UrlPath(id): UrlPath<String>, Json(patch): Json<AppPatch>) -> impl IntoResponse {
    if !crate::direct::is_app(&id) && !APPS.iter().any(|a| a.id == id) {
        return not_here();
    }
    let mut s = settings::load();
    let choice = s.other_apps.entry(id).or_default();
    if let Some(on) = patch.on {
        choice.on = on;
    }
    if let Some(model) = patch.model {
        choice.model = model;
    }
    settings::save(&mut s);
    get_apps().await.into_response()
}

/// `GET /api/other-apps/:id/models`: the models the app offers with its own account.
pub async fn get_app_models(UrlPath(id): UrlPath<String>) -> impl IntoResponse {
    let Some(app) = APPS.iter().find(|a| a.id == id) else { return not_here() };
    let Some(program) = app.find() else { return not_here() };
    match list_models(&program).await {
        Some(models) => Json(json!({ "models": models })).into_response(),
        None => StatusCode::BAD_GATEWAY.into_response(),
    }
}

async fn list_models(program: &Path) -> Option<Vec<Value>> {
    use tokio::io::AsyncReadExt;
    let args = ["models".to_string(), "--verbose".to_string()];
    let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned());
    let mut launched = launch(&program.to_string_lossy(), &args, &environment(), home.as_deref()).ok()?;
    drop(launched.stdin);
    tokio::spawn(async move {
        let mut lines = BufReader::new(launched.stderr).lines();
        while let Ok(Some(_)) = lines.next_line().await {}
    });
    let mut text = String::new();
    tokio::time::timeout(LIST_WAIT, launched.stdout.read_to_string(&mut text)).await.ok()?.ok()?;
    Some(parse_models(&text)).filter(|m| !m.is_empty())
}

/// `opencode models --verbose` prints each id on a line of its own, followed
/// by its details as JSON. Older versions print only the ids.
fn parse_models(text: &str) -> Vec<Value> {
    let mut models: Vec<(String, String)> = Vec::new();
    let mut details = String::new();
    for line in text.lines() {
        if line.starts_with('{') || line.starts_with(' ') || line.starts_with('}') {
            details.push_str(line);
            if line.starts_with('}') {
                let name = serde_json::from_str::<Value>(&details).ok().and_then(|d| d["name"].as_str().map(str::to_string));
                if let (Some(name), Some(last)) = (name, models.last_mut()) {
                    last.1 = name;
                }
                details.clear();
            }
        } else if line.contains('/') && !line.contains(char::is_whitespace) {
            models.push((line.to_string(), line.split_once('/').map_or(line, |(_, m)| m).to_string()));
        }
    }
    models
        .into_iter()
        .map(|(id, name)| {
            let from = id.split_once('/').map_or("", |(p, _)| p).to_string();
            json!({ "id": id, "name": name, "from": from })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_model_list_with_and_without_details() {
        let verbose = "opencode/big-pickle\n{\n  \"id\": \"big-pickle\",\n  \"name\": \"Big Pickle\"\n}\nacme/a/b\n{\n  \"name\": \"A B\"\n}\n";
        let models = parse_models(verbose);
        assert_eq!(models[0], json!({ "id": "opencode/big-pickle", "name": "Big Pickle", "from": "opencode" }));
        assert_eq!(models[1], json!({ "id": "acme/a/b", "name": "A B", "from": "acme" }));
        assert_eq!(parse_models("opencode/x\nWarning: something\n"), vec![json!({ "id": "opencode/x", "name": "x", "from": "opencode" })]);
    }

    #[test]
    fn errors_keep_the_apps_own_words() {
        let e = json!({ "code": -32603, "message": "Internal error: Invalid API key" });
        assert_eq!(in_plain_words("OpenCode", &e), "OpenCode couldn't answer. It says: Invalid API key");
        assert!(in_plain_words("OpenCode", &json!({ "code": -32000, "message": "Authentication required" })).contains("isn't signed in"));
    }

    #[test]
    fn off_or_missing_says_what_to_do() {
        let mut s = Settings::default();
        assert!(ready(&APPS[0], &s).err().unwrap().contains("switched off"));
        assert!(menu_entries(&s).is_empty());
        s.other_apps.insert("opencode".into(), AppChoice { on: true, model: String::new() });
        assert_eq!(ready(&APPS[0], &s).is_ok(), APPS[0].find().is_some());
    }

    #[test]
    fn finds_a_program_in_the_listed_folders() {
        let dir = std::env::temp_dir().join(format!("zwork-find-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(find_in("opencode", [dir.clone()].into_iter()).is_none());
        let file = dir.join(if cfg!(windows) { "opencode.cmd" } else { "opencode" });
        std::fs::write(&file, "").unwrap();
        assert_eq!(find_in("opencode", [dir.clone()].into_iter()), Some(file));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
