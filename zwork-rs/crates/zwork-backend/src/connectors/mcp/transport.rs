//! MCP transports behind one JSON-RPC [`Peer`].
//!
//! * **stdio** — a persistent child process (own process group, killed with
//!   the peer) speaking newline-delimited JSON-RPC.
//! * **Streamable HTTP** — every message is a POST; replies come back as a
//!   JSON body or an SSE stream. Session and protocol-version headers are
//!   threaded through automatically.
//! * **legacy SSE** — a long-lived GET stream that first announces a POST
//!   `endpoint`, then carries every reply.
//!
//! Before anything else the client probes for the stateless 2026-07-28
//! revision with `server/discover` and falls back to the `initialize`
//! handshake for older servers (see [`open`]). A 2026-07-28 server only
//! reports tool-list changes on a `subscriptions/listen` stream, which stays
//! open for the life of the connection (see [`listen`]).
//!
//! All three feed the same dispatcher, which matches responses to pending
//! requests by id, answers the few server→client requests a tool-only client
//! needs (`ping`, `roots/list`), and records `tools/list_changed`.

use crate::http_body::{self, CappedBody};
use super::config::TransportSpec;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::harness::types::AbortSignal;

/// Newest handshake revision we speak; servers may negotiate down.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// The stateless revision: no handshake, the version rides on every request.
pub const MODERN_VERSION: &str = "2026-07-28";
/// Newest revision that still uses `initialize`; anything at or below it in a
/// server's supported list can be reached through the handshake.
const LAST_HANDSHAKE_VERSION: &str = "2025-11-25";
/// `UnsupportedProtocolVersionError`.
const UNSUPPORTED_VERSION: i64 = -32022;
/// Codes only the 2026-07-28 revision defines (`HeaderMismatch`,
/// `MissingRequiredClientCapability`, `UnsupportedProtocolVersion`): seeing
/// one proves the server is modern.
const MODERN_ERRORS: std::ops::RangeInclusive<i64> = -32022..=-32020;
/// How long a stdio server gets to answer the `server/discover` probe.
/// Older servers may stay silent; that counts as "use the handshake".
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Wait before reopening a `subscriptions/listen` stream that dropped,
/// doubling up to the max; a stream that lasted longer than the max starts
/// over at the min.
const LISTEN_RETRY_MIN: Duration = if cfg!(test) { Duration::from_millis(20) } else { Duration::from_secs(2) };
const LISTEN_RETRY_MAX: Duration = if cfg!(test) { Duration::from_millis(80) } else { Duration::from_secs(60) };
const STDERR_TAIL_LINES: usize = 40;

#[derive(Debug, Clone)]
pub enum RpcError {
    /// The server answered with a JSON-RPC error.
    Remote { code: i64, message: String, data: Option<Value> },
    /// Non-success HTTP status from a remote server.
    Http(u16, String),
    /// The connection is gone (process exited, stream closed, network error).
    Transport(String),
    Timeout,
    Cancelled,
}

impl RpcError {
    /// Worth one reconnect-and-retry: the peer died or its session expired.
    pub fn is_connection_lost(&self) -> bool {
        matches!(self, RpcError::Transport(_) | RpcError::Http(404, _))
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RpcError::Remote { code, message, .. } => write!(f, "{message} (code {code})"),
            RpcError::Http(401, _) | RpcError::Http(403, _) => {
                write!(f, "the server rejected our credentials — check the Authorization header or API key for this connector")
            }
            RpcError::Http(status, body) if body.is_empty() => write!(f, "HTTP {status}"),
            RpcError::Http(status, body) => write!(f, "HTTP {status}: {body}"),
            RpcError::Transport(reason) => f.write_str(reason),
            RpcError::Timeout => f.write_str("timed out waiting for the server"),
            RpcError::Cancelled => f.write_str("cancelled"),
        }
    }
}

type Reply = oneshot::Sender<Result<Value, RpcError>>;

/// State shared between a peer and its I/O tasks.
struct Shared {
    pending: Mutex<HashMap<u64, Reply>>,
    next_id: AtomicU64,
    alive: AtomicBool,
    tools_changed: AtomicBool,
    /// Replies to server→client requests, routed through the writer.
    outbound: mpsc::UnboundedSender<Value>,
    stderr: Mutex<VecDeque<String>>,
    protocol_version: Mutex<Option<String>>,
    session_id: Mutex<Option<String>>,
    /// Set when speaking the stateless revision: every request then carries
    /// the version in `_meta` (and in headers on HTTP).
    modern: AtomicBool,
    /// Flips to true when the connection closes, so long-lived HTTP response
    /// streams (`subscriptions/listen`) stop reading.
    closed: watch::Sender<bool>,
    /// Per tool: the argument paths mirrored into `Mcp-Param-*` headers
    /// (from `x-mcp-header`, HTTP only; see [`param_headers`]).
    param_headers: Mutex<HashMap<String, Vec<ParamHeader>>>,
}

/// `(property path in the arguments, header name part)`.
pub type ParamHeader = (Vec<String>, String);

impl Shared {
    fn new(outbound: mpsc::UnboundedSender<Value>) -> Arc<Self> {
        Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            alive: AtomicBool::new(true),
            tools_changed: AtomicBool::new(false),
            outbound,
            stderr: Mutex::new(VecDeque::new()),
            protocol_version: Mutex::new(None),
            session_id: Mutex::new(None),
            modern: AtomicBool::new(false),
            closed: watch::Sender::new(false),
            param_headers: Mutex::new(HashMap::new()),
        })
    }

    /// Send a request and return the slot its reply will arrive in.
    fn start(&self, method: &str, params: Value) -> (u64, oneshot::Receiver<Result<Value, RpcError>>) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let params = if self.modern.load(Ordering::SeqCst) { with_modern_meta(params) } else { params };
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if self.outbound.send(msg).is_err() {
            self.fail(id, RpcError::Transport("connection closed".into()));
        }
        (id, rx)
    }

    fn dispatch(&self, msg: Value) {
        if let Value::Array(batch) = msg {
            return batch.into_iter().for_each(|m| self.dispatch(m));
        }
        let method = msg.get("method").and_then(Value::as_str);
        match (method, msg.get("id")) {
            (Some(method), Some(id)) => {
                let _ = self.outbound.send(answer_server_request(method, id.clone()));
            }
            (Some("notifications/tools/list_changed"), None) => self.tools_changed.store(true, Ordering::SeqCst),
            (Some("notifications/subscriptions/acknowledged"), None) => {
                if msg.pointer("/params/notifications/toolsListChanged") != Some(&Value::Bool(true)) {
                    tracing::info!("mcp: the server won't report tool-list changes; new tools show up after a reconnect");
                }
            }
            (Some(_), None) => {}
            (None, Some(id)) => {
                let Some(id) = id.as_u64().or_else(|| id.as_str().and_then(|s| s.parse().ok())) else { return };
                let Some(reply) = self.pending.lock().unwrap().remove(&id) else { return };
                let outcome = match msg.get("error") {
                    Some(err) => Err(remote_error(err)),
                    None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = reply.send(outcome);
            }
            (None, None) => {}
        }
    }

    fn fail(&self, id: u64, err: RpcError) {
        if let Some(reply) = self.pending.lock().unwrap().remove(&id) {
            let _ = reply.send(Err(err));
        }
    }

    /// The connection is gone: fail everything in flight.
    fn close(&self, reason: &str) {
        self.alive.store(false, Ordering::SeqCst);
        self.closed.send_replace(true);
        let reason = self.with_stderr(reason);
        for (_, reply) in self.pending.lock().unwrap().drain() {
            let _ = reply.send(Err(RpcError::Transport(reason.clone())));
        }
    }

    fn note_stderr(&self, line: String) {
        let mut tail = self.stderr.lock().unwrap();
        if tail.len() == STDERR_TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(line);
    }

    fn with_stderr(&self, reason: &str) -> String {
        let tail = self.stderr.lock().unwrap();
        if tail.is_empty() {
            return reason.to_string();
        }
        let lines: Vec<&str> = tail.iter().rev().take(8).map(String::as_str).collect::<Vec<_>>().into_iter().rev().collect();
        format!("{reason}\nserver output:\n{}", lines.join("\n"))
    }
}

fn remote_error(err: &Value) -> RpcError {
    RpcError::Remote {
        code: err.get("code").and_then(Value::as_i64).unwrap_or(-32603),
        message: err.get("message").and_then(Value::as_str).unwrap_or("unknown error").to_string(),
        data: err.get("data").cloned(),
    }
}

/// A modern server's JSON-RPC error inside a non-2xx HTTP body. Anything
/// else (an older server's error, HTML, nothing) stays an HTTP error.
fn modern_http_error(body: &str) -> Option<RpcError> {
    let err = serde_json::from_str::<Value>(body).ok()?.get("error")?.clone();
    MODERN_ERRORS.contains(&err.get("code")?.as_i64()?).then(|| remote_error(&err))
}

/// The per-request fields the stateless revision requires in `_meta`.
fn with_modern_meta(mut params: Value) -> Value {
    if !params.is_object() {
        params = json!({});
    }
    let meta = params.as_object_mut().unwrap().entry("_meta").or_insert_with(|| json!({}));
    if let Some(meta) = meta.as_object_mut() {
        meta.insert("io.modelcontextprotocol/protocolVersion".into(), json!(MODERN_VERSION));
        meta.insert("io.modelcontextprotocol/clientInfo".into(), json!({ "name": "zWork", "version": env!("CARGO_PKG_VERSION") }));
        // Form-mode elicitation: a server may ask the person a question
        // mid-call (see `elicit`).
        meta.insert("io.modelcontextprotocol/clientCapabilities".into(), json!({ "elicitation": { "form": {} } }));
    }
    params
}

/// A header value as the spec allows it: plain visible ASCII, else the
/// `=?base64?…?=` sentinel (also for values that look like the sentinel).
fn header_value(v: &str) -> String {
    use base64::Engine;
    let plain = !v.is_empty()
        && v.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && v.trim() == v
        && !(v.starts_with("=?base64?") && v.ends_with("?="));
    if plain {
        v.to_string()
    } else {
        format!("=?base64?{}?=", base64::engine::general_purpose::STANDARD.encode(v))
    }
}

/// The header string for an argument: strings as they are, integers in
/// decimal, booleans as `true`/`false`. `null` and other types: no header.
fn param_value(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => n.as_i64().map(|i| i.to_string()).or_else(|| n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15).map(|f| (f as i64).to_string())),
        _ => None,
    }
}

/// The `x-mcp-header` annotations of a tool's `inputSchema`, or why the
/// tool must be rejected (the spec's rules for Streamable HTTP: a token
/// name, unique ignoring case, only on string/integer/boolean properties
/// reached through `properties` alone).
pub fn param_headers(schema: &Value) -> Result<Vec<ParamHeader>, String> {
    fn scan(node: &Value, path: Option<&[String]>, out: &mut Vec<ParamHeader>) -> Result<(), String> {
        match node {
            Value::Array(items) => items.iter().try_for_each(|n| scan(n, None, out)),
            Value::Object(map) => {
                if let Some(name) = map.get("x-mcp-header") {
                    let path = path.ok_or("`x-mcp-header` sits where a header value can't be read from the arguments")?;
                    let name = name.as_str().filter(|n| !n.is_empty()).ok_or("`x-mcp-header` must be a non-empty string")?;
                    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) {
                        return Err(format!("`x-mcp-header` name `{name}` isn't a valid header name"));
                    }
                    if !matches!(map.get("type").and_then(Value::as_str), Some("string" | "integer" | "boolean")) {
                        return Err(format!("`x-mcp-header` `{name}` is on a property that isn't a string, integer or boolean"));
                    }
                    if out.iter().any(|(_, n)| n.eq_ignore_ascii_case(name)) {
                        return Err(format!("`x-mcp-header` name `{name}` is used twice"));
                    }
                    out.push((path.to_vec(), name.to_string()));
                }
                for (key, child) in map {
                    match (key.as_str(), child) {
                        ("properties", Value::Object(props)) => {
                            for (name, prop) in props {
                                let inner = path.map(|p| [p, std::slice::from_ref(name)].concat());
                                scan(prop, inner.as_deref(), out)?;
                            }
                        }
                        _ => scan(child, None, out)?,
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    let mut out = Vec::new();
    scan(schema, Some(&[]), &mut out)?;
    Ok(out)
}

/// A tool-only client has nothing to sample or elicit; answer what the spec
/// requires and decline the rest.
fn answer_server_request(method: &str, id: Value) -> Value {
    match method {
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "roots/list" => json!({ "jsonrpc": "2.0", "id": id, "result": { "roots": [] } }),
        _ => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("zWork does not support {method}") } }),
    }
}

/// Owns whatever keeps a connection alive; dropping it tears everything down.
enum Resource {
    Process { _guard: ProcessGuard },
    HttpSession { client: reqwest::Client, url: String, headers: BTreeMap<String, String> },
    None,
}

pub struct Peer {
    shared: Arc<Shared>,
    tasks: Vec<JoinHandle<()>>,
    resource: Resource,
}

impl Peer {
    pub fn is_alive(&self) -> bool {
        self.shared.alive.load(Ordering::SeqCst)
    }

    /// Speaking the 2026-07-28 revision.
    pub fn is_modern(&self) -> bool {
        self.shared.modern.load(Ordering::SeqCst)
    }

    /// Whether tool calls must mirror `x-mcp-header` parameters into headers:
    /// the 2026-07-28 revision over Streamable HTTP.
    pub fn mirrors_param_headers(&self) -> bool {
        self.is_modern() && matches!(self.resource, Resource::HttpSession { .. })
    }

    /// Replace the tools' header mappings (after a full `tools/list`).
    pub fn set_param_headers(&self, map: HashMap<String, Vec<ParamHeader>>) {
        *self.shared.param_headers.lock().unwrap() = map;
    }

    /// True once after the server announced its tool list changed.
    pub fn take_tools_changed(&self) -> bool {
        self.shared.tools_changed.swap(false, Ordering::SeqCst)
    }

    /// Append the server's recent stderr to an error, for diagnosis.
    pub fn explain(&self, err: &RpcError) -> String {
        self.shared.with_stderr(&err.to_string())
    }

    pub async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        signal: Option<&AbortSignal>,
    ) -> Result<Value, RpcError> {
        if !self.is_alive() {
            return Err(RpcError::Transport("connection closed".into()));
        }
        let (id, rx) = self.shared.start(method, params);
        let aborted = async {
            match signal {
                Some(s) => s.cancelled().await,
                None => std::future::pending().await,
            }
        };
        // Also covers the future being dropped (Stop aborts the whole turn).
        let mut guard = CancelOnDrop { peer: self, id, reason: "cancelled" };
        let outcome = tokio::select! {
            r = rx => {
                guard.id = u64::MAX;
                return r.unwrap_or_else(|_| Err(RpcError::Transport("connection closed".into())));
            }
            _ = tokio::time::sleep(timeout) => RpcError::Timeout,
            _ = aborted => RpcError::Cancelled,
        };
        if matches!(outcome, RpcError::Timeout) {
            guard.reason = "timeout";
        }
        Err(outcome)
    }

    pub fn notify(&self, method: &str, params: Value) {
        let mut msg = json!({ "jsonrpc": "2.0", "method": method });
        if !params.is_null() {
            msg["params"] = params;
        }
        let _ = self.shared.outbound.send(msg);
    }
}

/// Withdraws an unanswered request: forgets its reply slot and tells the
/// server to stop working on it. `id == u64::MAX` means it was answered.
struct CancelOnDrop<'a> {
    peer: &'a Peer,
    id: u64,
    reason: &'static str,
}

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        if self.id == u64::MAX {
            return;
        }
        self.peer.shared.pending.lock().unwrap().remove(&self.id);
        self.peer.notify("notifications/cancelled", json!({ "requestId": self.id, "reason": self.reason }));
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.shared.close("connection closed");
        self.tasks.iter().for_each(JoinHandle::abort);
        // Streamable HTTP: tell the server the session is over.
        if let Resource::HttpSession { client, url, headers } = &self.resource {
            let session = self.shared.session_id.lock().unwrap().clone();
            if let (Some(session), Ok(rt)) = (session, tokio::runtime::Handle::try_current()) {
                let req = with_headers(client.delete(url), headers).header("mcp-session-id", session);
                rt.spawn(async move {
                    let _ = req.send().await;
                });
            }
        }
    }
}

/// What the server told us about itself during `initialize`.
#[derive(Debug, Clone, Default)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub protocol_version: String,
    pub instructions: Option<String>,
}

/// Servers known to speak only the `initialize` handshake, by [`era_key`].
/// Kept for the life of the app so an older server pays for the
/// `server/discover` probe once, not on every reconnect.
fn handshake_only() -> &'static Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

/// Which server a spec points at: a hash of the command line for stdio, of
/// the URL for HTTP. Hashed because either can carry a key or token.
fn era_key(spec: &TransportSpec) -> Option<String> {
    use sha2::{Digest, Sha256};
    let raw = match spec {
        TransportSpec::Stdio { command, args, cwd, .. } => {
            format!("stdio\0{command}\0{}\0{}", args.join("\0"), cwd.as_deref().unwrap_or_default())
        }
        TransportSpec::Http { url, .. } => format!("http\0{url}"),
        TransportSpec::Sse { .. } => return None,
    };
    Some(Sha256::digest(raw.as_bytes()).iter().map(|b| format!("{b:02x}")).collect())
}

/// Connect, working out which revision the server speaks: probe with
/// `server/discover` (2026-07-28), fall back to the `initialize` handshake.
/// A server already known to need the handshake skips the probe, unless the
/// handshake then fails (it may have been updated since): then it's probed
/// again.
pub async fn open(spec: &TransportSpec, timeout: Duration) -> Result<(Peer, ServerInfo), String> {
    let key = era_key(spec);
    if let Some(k) = key.as_ref().filter(|k| handshake_only().lock().unwrap().contains(*k)) {
        match open_handshake(spec, timeout).await {
            Ok(opened) => return Ok(opened),
            Err(e) => {
                tracing::info!("mcp: the handshake failed on a server that used to need it ({e}); checking which revision it speaks now");
                handshake_only().lock().unwrap().remove(k);
            }
        }
    }
    let (opened, modern) = match open_modern(spec, timeout).await {
        Probe::Modern(peer, info) => (Ok((peer, info)), true),
        Probe::Failed(err) => (Err(err), false),
        // Same process: answer the handshake now.
        Probe::Legacy(Some(peer), probe_timed_out) => match initialize(&peer, timeout).await {
            Ok(info) => (Ok((peer, info)), false),
            // The probe knocked it over: start a fresh one.
            Err(_) if !peer.is_alive() => {
                drop(peer);
                (open_handshake(spec, timeout).await, false)
            }
            // A slow first start (say `npx` downloading the package) can
            // outlast the probe; a 2026-07-28-only server then refuses the
            // handshake. It's running now, so ask it again.
            Err(e @ RpcError::Remote { .. }) if probe_timed_out => match probe(peer, false, timeout).await {
                Probe::Modern(peer, info) => (Ok((peer, info)), true),
                Probe::Failed(err) => (Err(err), false),
                Probe::Legacy(Some(peer), _) => (Err(peer.explain(&e)), false),
                Probe::Legacy(None, _) => (Err(e.to_string()), false),
            },
            Err(e) => (Err(peer.explain(&e)), false),
        },
        Probe::Legacy(None, _) => (open_handshake(spec, timeout).await, false),
    };
    if let (Some(key), true) = (key, opened.is_ok()) {
        let mut known = handshake_only().lock().unwrap();
        if modern {
            known.remove(&key);
        } else {
            known.insert(key);
        }
    }
    opened
}

enum Probe {
    Modern(Peer, ServerInfo),
    /// Use the handshake: on the same stdio process, or (HTTP) a fresh
    /// connection. The flag says the probe went unanswered (timed out).
    Legacy(Option<Peer>, bool),
    /// A real failure (won't start, crashed, rejected credentials, …): today's error.
    Failed(String),
}

async fn open_modern(spec: &TransportSpec, timeout: Duration) -> Probe {
    let (peer, http) = match spec {
        TransportSpec::Stdio { command, args, env, cwd } => match spawn_stdio(command, args, env, cwd.as_deref()) {
            Ok(p) => (p, false),
            Err(e) => return Probe::Failed(e),
        },
        TransportSpec::Http { url, headers, .. } => match streamable_http(url, headers) {
            Ok(p) => (p, true),
            Err(e) => return Probe::Failed(e),
        },
        TransportSpec::Sse { .. } => return Probe::Legacy(None, false),
    };
    probe(peer, http, timeout).await
}

/// Ask `server/discover` and read the answer.
async fn probe(mut peer: Peer, http: bool, timeout: Duration) -> Probe {
    peer.shared.modern.store(true, Ordering::SeqCst);
    *peer.shared.protocol_version.lock().unwrap() = Some(MODERN_VERSION.into());
    let probe_timeout = if http { timeout } else { PROBE_TIMEOUT.min(timeout) };
    let outcome = peer.request("server/discover", json!({}), probe_timeout, None).await;
    let timed_out = matches!(outcome, Err(RpcError::Timeout));
    match classify(outcome, http) {
        Era::Modern(info) => {
            peer.tasks.push(tokio::spawn(listen(peer.shared.clone())));
            Probe::Modern(peer, info)
        }
        Era::Failed(e) => Probe::Failed(peer.explain(&e)),
        Era::Unsupported(msg) => Probe::Failed(msg),
        Era::Legacy if http => Probe::Legacy(None, timed_out),
        Era::Legacy => {
            peer.shared.modern.store(false, Ordering::SeqCst);
            *peer.shared.protocol_version.lock().unwrap() = None;
            Probe::Legacy(Some(peer), timed_out)
        }
    }
}

/// Keep a `subscriptions/listen` stream open for tool-list changes: a
/// 2026-07-28 server sends `notifications/tools/list_changed` only to a
/// client that asked for it there. Reopened after a drop (changes may have
/// been missed meanwhile, so the tool list is refetched); a server that
/// refuses the request is left alone. Ends with the connection.
async fn listen(shared: Arc<Shared>) {
    let mut wait = LISTEN_RETRY_MIN;
    loop {
        let opened = Instant::now();
        let (_, reply) = shared.start("subscriptions/listen", json!({ "notifications": { "toolsListChanged": true } }));
        let outcome = reply.await.unwrap_or_else(|_| Err(RpcError::Transport("connection closed".into())));
        if !shared.alive.load(Ordering::SeqCst) {
            return;
        }
        match outcome {
            // The server ended it on purpose (e.g. shutting down), or the
            // stream dropped: open a new one.
            Ok(_) | Err(RpcError::Transport(_)) => {}
            Err(RpcError::Http(status, _)) if status >= 500 => {}
            Err(e) => {
                tracing::info!("mcp: the server refused to report tool-list changes ({e}); new tools show up after a reconnect");
                return;
            }
        }
        shared.tools_changed.store(true, Ordering::SeqCst);
        if opened.elapsed() > LISTEN_RETRY_MAX {
            wait = LISTEN_RETRY_MIN;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(LISTEN_RETRY_MAX);
    }
}

#[derive(Debug)]
enum Era {
    Modern(ServerInfo),
    Legacy,
    Failed(RpcError),
    /// Modern, but no version in common with us.
    Unsupported(String),
}

/// Read the probe's outcome per the spec's backward-compatibility rules.
fn classify(outcome: Result<Value, RpcError>, http: bool) -> Era {
    let versions = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
    };
    match outcome {
        Ok(result) => {
            let supported = versions(result.get("supportedVersions"));
            if supported.iter().any(|v| v == MODERN_VERSION) {
                let str_at = |ptr: &str| result.pointer(ptr).and_then(Value::as_str).unwrap_or_default().to_string();
                return Era::Modern(ServerInfo {
                    name: str_at("/_meta/io.modelcontextprotocol~1serverInfo/name"),
                    version: str_at("/_meta/io.modelcontextprotocol~1serverInfo/version"),
                    protocol_version: MODERN_VERSION.into(),
                    instructions: result.get("instructions").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_string),
                });
            }
            pick_handshake(&supported)
        }
        Err(RpcError::Remote { code: UNSUPPORTED_VERSION, data, .. }) => {
            pick_handshake(&versions(data.as_ref().and_then(|d| d.get("supported"))))
        }
        Err(e @ RpcError::Remote { code, .. }) if MODERN_ERRORS.contains(&code) => Era::Failed(e),
        // Older servers answer unknown pre-handshake requests with some error.
        Err(RpcError::Remote { .. }) => Era::Legacy,
        Err(RpcError::Http(401 | 403, _)) => Era::Failed(outcome.unwrap_err()),
        // HTTP: a 4xx without a modern error body is an older server. A 5xx
        // is the server failing, whatever it speaks.
        Err(RpcError::Http(400..=499, _)) => Era::Legacy,
        // stdio: older servers may simply not answer.
        Err(RpcError::Timeout) if !http => Era::Legacy,
        Err(e) => Era::Failed(e),
    }
}

/// A modern server that doesn't take 2026-07-28: use the handshake if it
/// lists a handshake revision, else say which versions it wants.
fn pick_handshake(supported: &[String]) -> Era {
    if supported.is_empty() || supported.iter().any(|v| v.as_str() <= LAST_HANDSHAKE_VERSION) {
        return Era::Legacy;
    }
    Era::Unsupported(format!(
        "this connector needs MCP version {}, and zWork speaks {MODERN_VERSION} and {PROTOCOL_VERSION}",
        supported.join(", ")
    ))
}

/// The `initialize` handshake (revisions up to 2025-11-25), as before the probe.
async fn open_handshake(spec: &TransportSpec, timeout: Duration) -> Result<(Peer, ServerInfo), String> {
    match spec {
        TransportSpec::Stdio { command, args, env, cwd } => {
            let peer = spawn_stdio(command, args, env, cwd.as_deref())?;
            handshake(peer, timeout).await
        }
        TransportSpec::Http { url, headers, fallback_sse } => {
            let peer = streamable_http(url, headers)?;
            match initialize(&peer, timeout).await {
                Ok(info) => Ok((peer, info)),
                // A legacy SSE server rejects the POST handshake (404/405/…).
                Err(RpcError::Http(status, _)) if *fallback_sse && (400..500).contains(&status) && status != 401 && status != 403 => {
                    drop(peer);
                    handshake(legacy_sse(url, headers, timeout).await?, timeout).await
                }
                Err(e) => Err(peer.explain(&e)),
            }
        }
        TransportSpec::Sse { url, headers } => handshake(legacy_sse(url, headers, timeout).await?, timeout).await,
    }
}

async fn handshake(peer: Peer, timeout: Duration) -> Result<(Peer, ServerInfo), String> {
    match initialize(&peer, timeout).await {
        Ok(info) => Ok((peer, info)),
        Err(e) => Err(peer.explain(&e)),
    }
}

async fn initialize(peer: &Peer, timeout: Duration) -> Result<ServerInfo, RpcError> {
    let params = json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": { "name": "zWork", "version": env!("CARGO_PKG_VERSION") },
    });
    let result = peer.request("initialize", params, timeout, None).await?;
    let str_at = |ptr: &str| result.pointer(ptr).and_then(Value::as_str).unwrap_or_default().to_string();
    let info = ServerInfo {
        name: str_at("/serverInfo/name"),
        version: str_at("/serverInfo/version"),
        protocol_version: str_at("/protocolVersion"),
        instructions: result.get("instructions").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_string),
    };
    *peer.shared.protocol_version.lock().unwrap() = Some(info.protocol_version.clone()).filter(|v| !v.is_empty());
    peer.notify("notifications/initialized", Value::Null);
    Ok(info)
}

// ── stdio ───────────────────────────────────────────────────────────────────

pub(crate) struct ProcessGuard {
    _child: tokio::process::Child,
    #[cfg(unix)]
    pgid: Option<i32>,
    #[cfg(windows)]
    pid: Option<u32>,
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        // `npx`/`uvx` launchers fork the real server; take the whole group
        // down, not just the launcher (`kill_on_drop` covers the child).
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pgid), nix::sys::signal::Signal::SIGTERM);
        }
        // Windows: `cmd /C npx …` — killing cmd alone leaves node running.
        // Wait for it: `kill_on_drop` kills cmd right after this, and once
        // cmd is gone `/T` can no longer find the tree under it.
        #[cfg(windows)]
        if let Some(pid) = self.pid {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(0x0800_0000)
                .status();
        }
    }
}

/// A program we talk to over its input and output, stopped with everything it
/// started when the guard drops.
pub(crate) struct Launched {
    pub guard: ProcessGuard,
    pub stdin: tokio::process::ChildStdin,
    pub stdout: tokio::process::ChildStdout,
    pub stderr: tokio::process::ChildStderr,
}

pub(crate) fn launch(command: &str, args: &[String], env: &BTreeMap<String, String>, cwd: Option<&str>) -> Result<Launched, String> {
    use std::process::Stdio;

    // `cmd /C` starts even when the program is missing and only prints
    // "not recognized", so look it up first to keep the install hint.
    #[cfg(windows)]
    if !windows_can_run(command) {
        return Err(spawn_error(command, &std::io::Error::from(std::io::ErrorKind::NotFound)));
    }
    let mut cmd = if cfg!(windows) {
        // `npx` & co. are `.cmd` shims on Windows; only the shell resolves them.
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").arg(command).args(args);
        c
    } else {
        let mut c = tokio::process::Command::new(command);
        c.args(args);
        c
    };
    cmd.envs(env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    if let Some(dir) = cwd.filter(|d| !d.is_empty()) {
        cmd.current_dir(dir);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    // Without this every connector opens a console window beside the app.
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let mut child = cmd.spawn().map_err(|e| spawn_error(command, &e))?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
        return Err(format!("could not attach to `{command}`'s stdio"));
    };
    #[cfg(unix)]
    let pgid = child.id().map(|id| id as i32);
    #[cfg(windows)]
    let pid = child.id();
    let guard = ProcessGuard {
        _child: child,
        #[cfg(unix)]
        pgid,
        #[cfg(windows)]
        pid,
    };
    Ok(Launched { guard, stdin, stdout, stderr })
}

fn spawn_stdio(command: &str, args: &[String], env: &BTreeMap<String, String>, cwd: Option<&str>) -> Result<Peer, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let Launched { guard, mut stdin, stdout, stderr } = launch(command, args, env, cwd)?;
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let shared = Shared::new(tx);

    let writer = {
        let shared = shared.clone();
        tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                let mut line = msg.to_string();
                line.push('\n');
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    shared.close("the server stopped accepting input");
                    break;
                }
            }
        })
    };
    let reader = {
        let shared = shared.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Value>(line) {
                    Ok(msg) => shared.dispatch(msg),
                    // Servers that log to stdout: keep it for diagnostics.
                    Err(_) => shared.note_stderr(line.to_string()),
                }
            }
            shared.close("the server process exited");
        })
    };
    let stderr_tail = {
        let shared = shared.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                shared.note_stderr(line);
            }
        })
    };

    Ok(Peer {
        shared,
        tasks: vec![writer, reader, stderr_tail],
        resource: Resource::Process { _guard: guard },
    })
}

/// Whether `cmd /C command` would find something to run: a path that exists,
/// or a name on PATH with one of PATHEXT's extensions (`npx` is `npx.cmd`).
#[cfg(windows)]
fn windows_can_run(command: &str) -> bool {
    let p = std::path::Path::new(command);
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .filter(|e| !e.is_empty())
        .map(str::to_string)
        .collect();
    let hit = |base: &std::path::Path| {
        base.is_file() || exts.iter().any(|e| base.with_extension(e.trim_start_matches('.')).is_file())
    };
    if p.components().count() > 1 || p.is_absolute() {
        return hit(p);
    }
    std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).any(|dir| hit(&dir.join(p))))
        .unwrap_or(true)
}

/// "Not found" is the common failure for non-developers: say what to install.
fn spawn_error(command: &str, err: &std::io::Error) -> String {
    if err.kind() != std::io::ErrorKind::NotFound {
        return format!("could not start `{command}`: {err}");
    }
    let bin = std::path::Path::new(command).file_name().and_then(|n| n.to_str()).unwrap_or(command);
    // zWork installs these itself (crate::runtime); say so instead of
    // sending the user off to install developer tools.
    if matches!(bin, "npx" | "node" | "npm" | "uvx" | "uv" | "python" | "python3" | "pip") {
        match crate::runtime::status() {
            crate::runtime::Status::Installing { step } => {
                return format!("zWork is still setting up `{bin}` ({step}) — this connector will start when it's done");
            }
            crate::runtime::Status::Failed { error } => {
                return format!("`{bin}` isn't available because zWork's tool setup failed ({error}). Retry it in Settings.");
            }
            _ => {}
        }
    }
    let hint = match bin {
        "npx" | "node" | "npm" | "pnpm" => " — install Node.js from https://nodejs.org",
        "uvx" | "uv" => " — install uv from https://docs.astral.sh/uv/",
        "python" | "python3" | "pip" => " — install Python from https://python.org",
        "docker" => " — install Docker Desktop from https://docker.com",
        "bunx" | "bun" => " — install Bun from https://bun.sh",
        "deno" => " — install Deno from https://deno.com",
        _ => "",
    };
    format!("`{command}` was not found on this computer{hint}")
}

// ── Streamable HTTP ─────────────────────────────────────────────────────────

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("could not create HTTP client: {e}"))
}

fn with_headers(mut req: reqwest::RequestBuilder, headers: &BTreeMap<String, String>) -> reqwest::RequestBuilder {
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    req
}

fn streamable_http(url: &str, headers: &BTreeMap<String, String>) -> Result<Peer, String> {
    reqwest::Url::parse(url).map_err(|e| format!("invalid server URL `{url}`: {e}"))?;
    let client = http_client()?;
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let shared = Shared::new(tx);

    let writer = {
        let (shared, client, url, headers) = (shared.clone(), client.clone(), url.to_string(), headers.clone());
        tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                // Each message is its own POST so parallel tool calls overlap.
                let (shared, client, url, headers) = (shared.clone(), client.clone(), url.clone(), headers.clone());
                tokio::spawn(async move { post_streamable(&shared, &client, &url, &headers, msg).await });
            }
        })
    };
    Ok(Peer {
        shared,
        tasks: vec![writer],
        resource: Resource::HttpSession { client, url: url.to_string(), headers: headers.clone() },
    })
}

async fn post_streamable(shared: &Shared, client: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, msg: Value) {
    let id = msg.get("id").and_then(Value::as_u64).filter(|_| msg.get("method").is_some());
    let fail = |err: RpcError| {
        if let Some(id) = id {
            shared.fail(id, err);
        }
    };
    let mut req = with_headers(client.post(url), headers)
        .header("accept", "application/json, text/event-stream")
        .json(&msg);
    if shared.modern.load(Ordering::SeqCst) {
        if let Some(method) = msg.get("method").and_then(Value::as_str) {
            req = req.header("mcp-method", method);
            if method == "tools/call" {
                let mapped = msg.pointer("/params/name").and_then(Value::as_str).and_then(|n| shared.param_headers.lock().unwrap().get(n).cloned());
                for (path, name) in mapped.into_iter().flatten() {
                    let value = path.iter().fold(msg.pointer("/params/arguments"), |v, key| v.and_then(|v| v.get(key))).and_then(param_value);
                    if let Some(value) = value {
                        req = req.header(format!("mcp-param-{name}"), header_value(&value));
                    }
                }
            }
            if matches!(method, "tools/call" | "resources/read" | "prompts/get") {
                let name = msg.pointer("/params/name").or_else(|| msg.pointer("/params/uri")).and_then(Value::as_str);
                if let Some(name) = name {
                    req = req.header("mcp-name", header_value(name));
                }
            }
        }
    }
    if let Some(session) = shared.session_id.lock().unwrap().clone() {
        req = req.header("mcp-session-id", session);
    }
    if let Some(version) = shared.protocol_version.lock().unwrap().clone() {
        req = req.header("mcp-protocol-version", version);
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return fail(RpcError::Transport(format!("could not reach {url}: {e}"))),
    };
    let status = resp.status();
    if let Some(session) = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        *shared.session_id.lock().unwrap() = Some(session.to_string());
    }
    if status.as_u16() == 404 && shared.session_id.lock().unwrap().is_some() {
        return shared.close("the server ended the session");
    }
    if !status.is_success() {
        let body = resp.error_text().await;
        return fail(modern_http_error(&body).unwrap_or_else(|| RpcError::Http(status.as_u16(), body.chars().take(300).collect())));
    }
    if status.as_u16() == 202 || status.as_u16() == 204 {
        return;
    }
    let is_sse = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("text/event-stream"));
    if is_sse {
        let mut parser = SseParser::default();
        let mut stream = resp.bytes_stream();
        let mut closed = shared.closed.subscribe();
        use futures_util::StreamExt;
        loop {
            // A `subscriptions/listen` stream never ends on its own: stop
            // reading when the connection is dropped, which closes it.
            let chunk = tokio::select! {
                c = stream.next() => c,
                _ = closed.wait_for(|c| *c) => None,
            };
            let Some(Ok(chunk)) = chunk else { break };
            for event in parser.push(&chunk) {
                if let Ok(msg) = serde_json::from_str::<Value>(&event.data) {
                    shared.dispatch(msg);
                }
            }
        }
        // Stream closed; anything still waiting on this POST never got an answer.
        fail(RpcError::Transport("the server closed the response stream early".into()));
    } else {
        match resp.json_capped::<Value>(http_body::LARGE).await {
            Ok(msg) => shared.dispatch(msg),
            Err(e) => fail(RpcError::Transport(format!("unreadable response from {url}: {e}"))),
        }
    }
}

// ── legacy SSE ──────────────────────────────────────────────────────────────

async fn legacy_sse(url: &str, headers: &BTreeMap<String, String>, timeout: Duration) -> Result<Peer, String> {
    use futures_util::StreamExt;
    let base = reqwest::Url::parse(url).map_err(|e| format!("invalid server URL `{url}`: {e}"))?;
    let client = http_client()?;
    let resp = with_headers(client.get(url), headers)
        .header("accept", "text/event-stream")
        .send()
        .await
        .map_err(|e| format!("could not reach {url}: {e}"))?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        return Err(RpcError::Http(status, resp.error_text().await.chars().take(300).collect()).to_string());
    }

    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let shared = Shared::new(tx);
    let (endpoint_tx, endpoint_rx) = oneshot::channel::<String>();

    let reader = {
        let shared = shared.clone();
        tokio::spawn(async move {
            let mut endpoint_tx = Some(endpoint_tx);
            let mut parser = SseParser::default();
            let mut stream = resp.bytes_stream();
            while let Some(Ok(chunk)) = stream.next().await {
                for event in parser.push(&chunk) {
                    match event.name.as_deref() {
                        Some("endpoint") => {
                            if let Some(tx) = endpoint_tx.take() {
                                let _ = tx.send(event.data);
                            }
                        }
                        None | Some("message") => {
                            if let Ok(msg) = serde_json::from_str::<Value>(&event.data) {
                                shared.dispatch(msg);
                            }
                        }
                        Some(_) => {}
                    }
                }
            }
            shared.close("the server closed the event stream");
        })
    };

    let endpoint = match tokio::time::timeout(timeout, endpoint_rx).await {
        Ok(Ok(path)) => base.join(path.trim()).map_err(|e| format!("server sent an invalid endpoint: {e}"))?,
        _ => {
            reader.abort();
            return Err(format!("{url} did not announce an MCP endpoint (is this an MCP SSE server?)"));
        }
    };

    let writer = {
        let (shared, client, headers) = (shared.clone(), client.clone(), headers.clone());
        tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                let id = msg.get("id").and_then(Value::as_u64).filter(|_| msg.get("method").is_some());
                let sent = with_headers(client.post(endpoint.clone()), &headers).json(&msg).send().await;
                let err = match sent {
                    Ok(r) if r.status().is_success() => continue,
                    Ok(r) => RpcError::Http(r.status().as_u16(), String::new()),
                    Err(e) => RpcError::Transport(format!("could not reach the server: {e}")),
                };
                if let Some(id) = id {
                    shared.fail(id, err);
                }
            }
        })
    };
    Ok(Peer { shared, tasks: vec![reader, writer], resource: Resource::None })
}

// ── SSE parsing ─────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
struct SseEvent {
    name: Option<String>,
    data: String,
}

/// Incremental `text/event-stream` parser that keeps event names (the
/// harness's provider decoder only needs `data:` and drops them).
#[derive(Default)]
struct SseParser {
    buf: Vec<u8>,
    name: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(nl) = self.buf.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = self.buf.drain(..=nl).collect();
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    events.push(SseEvent { name: self.name.take(), data: self.data.join("\n") });
                    self.data.clear();
                }
                self.name = None;
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.name = Some(value.to_string()),
                "data" => self.data.push(value.to_string()),
                _ => {}
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_parser_handles_split_chunks_and_names() {
        let mut p = SseParser::default();
        assert!(p.push(b"event: endpoint\r\ndata: /messages?sess").is_empty());
        let events = p.push(b"ion=1\r\n\r\ndata: {\"a\":1}\n\n: comment\n\n");
        assert_eq!(
            events,
            vec![
                SseEvent { name: Some("endpoint".into()), data: "/messages?session=1".into() },
                SseEvent { name: None, data: "{\"a\":1}".into() },
            ]
        );
    }

    #[tokio::test]
    async fn dispatch_resolves_pending_and_answers_pings() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let shared = Shared::new(tx);
        let (reply_tx, reply_rx) = oneshot::channel();
        shared.pending.lock().unwrap().insert(7, reply_tx);
        shared.dispatch(json!([
            { "jsonrpc": "2.0", "id": 7, "result": { "ok": true } },
            { "jsonrpc": "2.0", "id": "srv-1", "method": "ping" },
            { "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }
        ]));
        assert_eq!(reply_rx.await.unwrap().unwrap(), json!({ "ok": true }));
        assert_eq!(rx.recv().await.unwrap(), json!({ "jsonrpc": "2.0", "id": "srv-1", "result": {} }));
        assert!(shared.tools_changed.load(Ordering::SeqCst));
    }

    /// End-to-end over a real child process: a tiny shell MCP server.
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_handshake_and_call() {
        let script = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"sh","version":"1"},"instructions":"be nice"}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
    *'"id"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Method not found"}}\n' "$id" ;;
  esac
done"#;
        let spec = TransportSpec::Stdio { command: "sh".into(), args: vec!["-c".into(), script.into()], env: BTreeMap::new(), cwd: None };
        let (peer, info) = open(&spec, Duration::from_secs(5)).await.unwrap();
        assert_eq!((info.name.as_str(), info.instructions.as_deref()), ("sh", Some("be nice")));
        let tools = peer.request("tools/list", json!({}), Duration::from_secs(5), None).await.unwrap();
        assert_eq!(tools["tools"][0]["name"], "echo");
    }

    fn sh(script: &str) -> TransportSpec {
        TransportSpec::Stdio { command: "sh".into(), args: vec!["-c".into(), script.into()], env: BTreeMap::new(), cwd: None }
    }

    /// A 2026-07-28-only server: answers `server/discover`, refuses
    /// `initialize`, and only serves requests that carry the version in `_meta`.
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_modern_server_gets_discover_and_meta() {
        let script = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"supports 2026-07-28 only"}}\n' "$id" ;;
    *'"io.modelcontextprotocol/protocolVersion":"2026-07-28"'*)
      case "$line" in
        *'"server/discover"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"modern","version":"2"}},"instructions":"new style"}}\n' "$id" ;;
        *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","tools":[{"name":"echo","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
        *'"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"input_required","inputRequests":{}}}\n' "$id" ;;
      esac ;;
    *'"id"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32602,"message":"missing _meta"}}\n' "$id" ;;
  esac
done"#;
        let (peer, info) = open(&sh(script), Duration::from_secs(5)).await.unwrap();
        assert_eq!(
            (info.name.as_str(), info.version.as_str(), info.protocol_version.as_str(), info.instructions.as_deref()),
            ("modern", "2", MODERN_VERSION, Some("new style"))
        );
        let tools = peer.request("tools/list", json!({}), Duration::from_secs(5), None).await.unwrap();
        assert_eq!(tools["tools"][0]["name"], "echo");
        // The transport hands an `input_required` result back as it is;
        // `elicit::call` answers it (see its tests).
        let result = peer.request("tools/call", json!({ "name": "echo" }), Duration::from_secs(5), None).await.unwrap();
        assert_eq!(result["resultType"], "input_required");
    }

    /// An older server that ignores the probe entirely: after the probe
    /// times out we still get the handshake, on the same process.
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_silent_legacy_server_falls_back_after_the_probe_times_out() {
        let script = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"quiet","version":"1"}}}\n' "$id" ;;
  esac
done"#;
        let (_peer, info) = open(&sh(script), Duration::from_millis(800)).await.unwrap();
        assert_eq!((info.name.as_str(), info.protocol_version.as_str()), ("quiet", "2025-06-18"));
    }

    /// Error -32022 listing a handshake revision means: use `initialize`.
    /// Listing only versions we don't know means: say so, don't fall back.
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_unsupported_version_picks_from_the_supported_list() {
        let script = |supported: &str| {
            format!(
                r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"server/discover"'*) printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32022,"message":"Unsupported protocol version","data":{{"supported":[{supported}],"requested":"2026-07-28"}}}}}}\n' "$id" ;;
    *'"initialize"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":"2025-06-18","capabilities":{{}},"serverInfo":{{"name":"dual","version":"1"}}}}}}\n' "$id" ;;
  esac
done"#
            )
        };
        let (_peer, info) = open(&sh(&script(r#""2027-01-01","2025-06-18""#)), Duration::from_secs(5)).await.unwrap();
        assert_eq!(info.name, "dual");
        let err = open(&sh(&script(r#""2027-01-01""#)), Duration::from_secs(5)).await.err().unwrap();
        assert_eq!(err, "this connector needs MCP version 2027-01-01, and zWork speaks 2026-07-28 and 2025-06-18");
    }

    /// The second connect to a known handshake-only server skips the probe.
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_legacy_answer_is_remembered_across_reconnects() {
        let log = std::env::temp_dir().join(format!("zwork-mcp-era-{}-{:?}.log", std::process::id(), std::time::SystemTime::now()));
        let script = format!(
            r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  printf '%s\n' "$line" | sed -n 's/.*"method":"\([^"]*\)".*/\1/p' >> '{}'
  case "$line" in
    *'"initialize"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":"2025-06-18","capabilities":{{}},"serverInfo":{{"name":"old","version":"1"}}}}}}\n' "$id" ;;
    *'"id"'*) printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32601,"message":"Method not found"}}}}\n' "$id" ;;
  esac
done"#,
            log.display()
        );
        for _ in 0..2 {
            let (peer, _) = open(&sh(&script), Duration::from_secs(5)).await.unwrap();
            // Let the `initialized` notification reach the log, then reconnect.
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(peer);
        }
        let methods = std::fs::read_to_string(&log).unwrap();
        let _ = std::fs::remove_file(&log);
        assert_eq!(methods.matches("server/discover").count(), 1, "{methods}");
        assert_eq!(methods.matches("\ninitialize\n").count() + methods.starts_with("initialize\n") as usize, 2, "{methods}");
    }

    /// Answers like a 2026-07-28-only server: `server/discover` yes,
    /// `initialize` no.
    const MODERN_ONLY: &str = r#"
  case "$line" in
    *'"server/discover"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"modern","version":"2"}}}}\n' "$id" ;;
    *'"id"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Method not found"}}\n' "$id" ;;
  esac"#;
    const LEGACY_ONLY: &str = r#"
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"old","version":"1"}}}\n' "$id" ;;
    *'"id"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Method not found"}}\n' "$id" ;;
  esac"#;

    /// A server remembered as handshake-only that has since moved to
    /// 2026-07-28 (`npx -y` picked up a new release) is probed again.
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_remembered_legacy_server_is_probed_again_when_the_handshake_fails() {
        let flag = std::env::temp_dir().join(format!("zwork-mcp-upgrade-{}-{:?}", std::process::id(), std::time::SystemTime::now()));
        std::fs::write(&flag, "old").unwrap();
        let script = format!(
            r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  if [ "$(cat '{}')" = old ]; then {LEGACY_ONLY}
  else {MODERN_ONLY}
  fi
done"#,
            flag.display()
        );
        let (peer, info) = open(&sh(&script), Duration::from_secs(5)).await.unwrap();
        assert_eq!(info.name, "old");
        drop(peer);
        std::fs::write(&flag, "new").unwrap();
        let opened = open(&sh(&script), Duration::from_secs(5)).await;
        let _ = std::fs::remove_file(&flag);
        let (_peer, info) = opened.unwrap();
        assert_eq!((info.name.as_str(), info.protocol_version.as_str()), ("modern", MODERN_VERSION));
    }

    /// A 2026-07-28-only server that starts slower than the probe waits
    /// (first `npx` download) refuses the handshake that follows; it's asked
    /// again instead of failing with "Method not found".
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_slow_starting_modern_server_is_probed_again() {
        let script = format!(
            r#"sleep 1.3
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'){MODERN_ONLY}
done"#
        );
        let (_peer, info) = open(&sh(&script), Duration::from_millis(1000)).await.unwrap();
        assert_eq!((info.name.as_str(), info.protocol_version.as_str()), ("modern", MODERN_VERSION));
    }

    /// A server that dies on start still shows why, as before the probe.
    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_crash_still_shows_the_server_output() {
        let err = open(&sh("echo 'boom: missing API key' >&2; sleep 0.3; exit 1"), Duration::from_secs(5)).await.err().unwrap();
        assert!(err.contains("the server process exited") && err.contains("boom: missing API key"), "{err}");
    }

    #[test]
    fn header_values_use_the_base64_sentinel_when_needed() {
        assert_eq!(header_value("get_weather"), "get_weather");
        assert_eq!(header_value("Hello, 世界"), "=?base64?SGVsbG8sIOS4lueVjA==?=");
        assert_eq!(header_value(" padded "), "=?base64?IHBhZGRlZCA=?=");
        // The spec doesn't say how to send an empty value; we encode it, as
        // a server that decodes the sentinel then reads "" (pinned on purpose).
        assert_eq!(header_value(""), "=?base64??=");
        assert_eq!(header_value("=?base64?literal?="), "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?=");
    }

    /// One-route HTTP server that records each POST's headers and body and
    /// answers with `reply(method, headers)`.
    async fn http_server(
        reply: fn(&str, &axum::http::HeaderMap) -> (u16, Value),
    ) -> (String, Arc<Mutex<Vec<(axum::http::HeaderMap, Value)>>>) {
        use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
        type Seen = Arc<Mutex<Vec<(axum::http::HeaderMap, Value)>>>;
        let seen: Seen = Default::default();
        let app = Router::new()
            .route(
                "/mcp",
                post(move |State(seen): State<Seen>, headers: axum::http::HeaderMap, Json(body): Json<Value>| async move {
                    seen.lock().unwrap().push((headers.clone(), body.clone()));
                    let method = body.get("method").and_then(Value::as_str).unwrap_or_default();
                    if body.get("id").is_none() {
                        return (StatusCode::ACCEPTED, Json(Value::Null));
                    }
                    let (status, mut msg) = reply(method, &headers);
                    msg["jsonrpc"] = json!("2.0");
                    msg["id"] = body["id"].clone();
                    (StatusCode::from_u16(status).unwrap(), Json(msg))
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, seen)
    }

    fn http(url: &str) -> TransportSpec {
        TransportSpec::Http { url: url.into(), headers: BTreeMap::new(), fallback_sse: true }
    }

    #[tokio::test]
    async fn http_modern_server_gets_the_required_headers() {
        let (url, seen) = http_server(|method, headers| {
            let version = headers.get("mcp-protocol-version").and_then(|v| v.to_str().ok());
            if version != Some(MODERN_VERSION) || headers.get("mcp-method").and_then(|v| v.to_str().ok()) != Some(method) {
                return (400, json!({ "error": { "code": -32020, "message": "Header mismatch" } }));
            }
            match method {
                "server/discover" => (200, json!({ "result": { "resultType": "complete", "supportedVersions": [MODERN_VERSION], "capabilities": {}, "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "web", "version": "3" } } } })),
                _ => (200, json!({ "result": { "resultType": "complete", "content": [] } })),
            }
        })
        .await;
        let (peer, info) = open(&http(&url), Duration::from_secs(5)).await.unwrap();
        assert_eq!((info.name.as_str(), info.protocol_version.as_str()), ("web", MODERN_VERSION));
        peer.request("tools/call", json!({ "name": "météo", "arguments": {} }), Duration::from_secs(5), None).await.unwrap();
        let seen = seen.lock().unwrap();
        let (headers, body) = seen.iter().rev().find(|(_, b)| b["method"] == "tools/call").unwrap();
        assert_eq!(headers["mcp-name"], header_value("météo").as_str());
        assert_eq!(body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"], MODERN_VERSION);
        assert!(seen.iter().all(|(_, b)| b["method"] != "initialize"));
    }

    #[tokio::test]
    async fn http_legacy_server_400_falls_back_to_initialize() {
        // What the 2025 TypeScript SDK answers to anything before `initialize`.
        let (url, seen) = http_server(|method, _| match method {
            "initialize" => (200, json!({ "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "old-web", "version": "1" } } })),
            _ => (400, json!({ "error": { "code": -32000, "message": "Bad Request: Server not initialized" } })),
        })
        .await;
        let (_peer, info) = open(&http(&url), Duration::from_secs(5)).await.unwrap();
        assert_eq!((info.name.as_str(), info.protocol_version.as_str()), ("old-web", "2025-06-18"));
        let seen = seen.lock().unwrap();
        let init = seen.iter().find(|(_, b)| b["method"] == "initialize").unwrap();
        assert!(init.0.get("mcp-method").is_none() && init.1["params"].get("_meta").is_none());
    }

    /// A 5xx is the server failing, not a sign of an older server: show it,
    /// don't fall back to the handshake.
    #[tokio::test]
    async fn http_server_error_on_the_probe_is_not_a_fallback() {
        let (url, seen) = http_server(|_, _| (503, json!({ "error": { "code": -32603, "message": "down for maintenance" } }))).await;
        let err = open(&http(&url), Duration::from_secs(5)).await.err().unwrap();
        assert!(err.contains("503"), "{err}");
        assert!(seen.lock().unwrap().iter().all(|(_, b)| b["method"] != "initialize"));
    }

    #[tokio::test]
    async fn http_rejected_credentials_show_todays_error() {
        let (url, seen) = http_server(|_, _| (401, json!({ "error": { "code": -32001, "message": "no" } }))).await;
        let err = open(&http(&url), Duration::from_secs(5)).await.err().unwrap();
        assert!(err.contains("rejected our credentials"), "{err}");
        assert_eq!(seen.lock().unwrap().len(), 1, "no fallback after a 401");
    }

    // ── subscriptions/listen ────────────────────────────────────────────────

    /// A modern HTTP server whose `subscriptions/listen` answers come from
    /// `listen(n)` (n = how many listens came before): `Some(events)` is an
    /// SSE stream that sends them and then stays open iff `keep_open`;
    /// `None` is a JSON error. Returns the URL, the arrival time of each
    /// listen POST, and a receiver that fires when a stream is dropped by the
    /// client.
    async fn listen_server(
        listen: fn(usize) -> (Vec<Value>, bool),
        refuse: bool,
    ) -> (String, Arc<Mutex<Vec<Instant>>>, Arc<Mutex<Vec<oneshot::Receiver<()>>>>) {
        use axum::{body::Body, extract::State, http::StatusCode, response::IntoResponse, routing::post, Json, Router};
        type St = (Arc<Mutex<Vec<Instant>>>, Arc<Mutex<Vec<oneshot::Receiver<()>>>>);
        let st: St = Default::default();
        let app = Router::new()
            .route(
                "/mcp",
                post(move |State((times, closed)): State<St>, Json(body): Json<Value>| async move {
                    let id = body["id"].clone();
                    match body["method"].as_str().unwrap_or_default() {
                        "server/discover" => Json(json!({ "jsonrpc": "2.0", "id": id, "result": {
                            "resultType": "complete", "supportedVersions": [MODERN_VERSION], "capabilities": { "tools": { "listChanged": true } },
                            "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "web", "version": "1" } } } }))
                        .into_response(),
                        "subscriptions/listen" if refuse => {
                            times.lock().unwrap().push(Instant::now());
                            Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "no listening here" } })).into_response()
                        }
                        "subscriptions/listen" => {
                            let n = {
                                let mut t = times.lock().unwrap();
                                t.push(Instant::now());
                                t.len() - 1
                            };
                            let (events, keep_open) = listen(n);
                            let (tx, rx) = mpsc::channel::<Result<String, std::io::Error>>(8);
                            let (gone_tx, gone_rx) = oneshot::channel();
                            closed.lock().unwrap().push(gone_rx);
                            tokio::spawn(async move {
                                for e in events {
                                    let _ = tx.send(Ok(format!("data: {e}\n\n"))).await;
                                }
                                if keep_open {
                                    tx.closed().await;
                                    let _ = gone_tx.send(());
                                }
                            });
                            let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
                            (StatusCode::OK, [("content-type", "text/event-stream")], body).into_response()
                        }
                        _ => Json(json!({ "jsonrpc": "2.0", "id": id, "result": { "resultType": "complete", "tools": [] } })).into_response(),
                    }
                }),
            )
            .with_state(st.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, st.0, st.1)
    }

    fn ack() -> Value {
        json!({ "jsonrpc": "2.0", "method": "notifications/subscriptions/acknowledged", "params": { "notifications": { "toolsListChanged": true } } })
    }

    fn changed() -> Value {
        json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" })
    }

    async fn until(what: &str, mut ok: impl FnMut() -> bool) {
        for _ in 0..200 {
            if ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out waiting for {what}");
    }

    #[tokio::test]
    async fn listen_reports_changes_and_ends_with_the_connection() {
        let (url, times, closed) = listen_server(|_| (vec![ack(), changed()], true), false).await;
        let (peer, _) = open(&http(&url), Duration::from_secs(5)).await.unwrap();
        until("the change", || peer.take_tools_changed()).await;
        assert_eq!(times.lock().unwrap().len(), 1, "the stream is kept, not reopened");
        // Dropping the connection closes the stream the server holds open.
        let still_open = closed.lock().unwrap().pop().unwrap();
        drop(peer);
        tokio::time::timeout(Duration::from_secs(3), still_open).await.expect("stream was not closed").unwrap();
    }

    #[tokio::test]
    async fn listen_reopens_after_a_drop_and_refetches() {
        // No change notification at all: the drop alone means some may have been missed.
        let (url, times, _closed) = listen_server(|n| (vec![ack()], n > 0), false).await;
        let (peer, _) = open(&http(&url), Duration::from_secs(5)).await.unwrap();
        until("a second stream", || times.lock().unwrap().len() >= 2).await;
        assert!(peer.take_tools_changed());
    }

    #[tokio::test]
    async fn listen_waits_longer_after_each_drop() {
        let (url, times, _closed) = listen_server(|_| (vec![ack()], false), false).await;
        let (_peer, _) = open(&http(&url), Duration::from_secs(5)).await.unwrap();
        until("five listens", || times.lock().unwrap().len() >= 5).await;
        let t = times.lock().unwrap().clone();
        let gaps: Vec<Duration> = t.windows(2).map(|w| w[1] - w[0]).collect();
        // Test constants: 20 ms doubling to 80 ms (2 s to 60 s in production).
        for (gap, min) in gaps.iter().zip([20u64, 40, 80, 80]) {
            assert!(*gap >= Duration::from_millis(min), "{gaps:?}");
        }
    }

    #[tokio::test]
    async fn listen_stops_when_the_server_refuses() {
        let (url, times, _closed) = listen_server(|_| (vec![], false), true).await;
        let (peer, _) = open(&http(&url), Duration::from_secs(5)).await.unwrap();
        until("the one listen", || times.lock().unwrap().len() == 1).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(times.lock().unwrap().len(), 1, "asked again after a refusal");
        assert!(!peer.take_tools_changed(), "a refusal is not a change");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_listen_delivers_a_change() {
        let script = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"server/discover"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"m","version":"1"}}}}\n' "$id" ;;
    *'"subscriptions/listen"'*'"toolsListChanged":true'*) printf '{"jsonrpc":"2.0","method":"notifications/subscriptions/acknowledged","params":{"notifications":{"toolsListChanged":true}}}\n{"jsonrpc":"2.0","method":"notifications/tools/list_changed","params":{"_meta":{"io.modelcontextprotocol/subscriptionId":%s}}}\n' "$id" ;;
  esac
done"#;
        let (peer, _) = open(&sh(script), Duration::from_secs(5)).await.unwrap();
        until("the change", || peer.take_tools_changed()).await;
    }

    // ── x-mcp-header ────────────────────────────────────────────────────────

    #[test]
    fn x_mcp_header_annotations_are_read_and_checked() {
        let ok = param_headers(&json!({ "type": "object", "properties": {
            "region": { "type": "string", "x-mcp-header": "Region" },
            "opts": { "type": "object", "properties": { "n": { "type": "integer", "x-mcp-header": "N" }, "on": { "type": "boolean", "x-mcp-header": "On" } } },
            "query": { "type": "string" }
        }}))
        .unwrap();
        assert_eq!(ok.len(), 3);
        assert!(ok.contains(&(vec!["region".into()], "Region".into())));
        assert!(ok.contains(&(vec!["opts".into(), "n".into()], "N".into())));
        assert_eq!(param_headers(&json!({ "type": "object" })).unwrap(), vec![]);

        let bad = |schema: Value| param_headers(&json!({ "type": "object", "properties": schema })).unwrap_err();
        assert!(bad(json!({ "a": { "type": "string", "x-mcp-header": "" } })).contains("non-empty"));
        assert!(bad(json!({ "a": { "type": "string", "x-mcp-header": "Bad Name" } })).contains("valid header name"));
        assert!(bad(json!({ "a": { "type": "string", "x-mcp-header": "A\r\nB" } })).contains("valid header name"));
        assert!(bad(json!({ "a": { "type": "number", "x-mcp-header": "A" } })).contains("isn't a string"));
        assert!(bad(json!({ "a": { "type": "string", "x-mcp-header": "A" }, "b": { "type": "string", "x-mcp-header": "a" } })).contains("twice"));
        // Through an array, a composition keyword or a $ref: not statically reachable.
        assert!(bad(json!({ "l": { "type": "array", "items": { "type": "string", "x-mcp-header": "A" } } })).contains("can't be read"));
        assert!(bad(json!({ "l": { "oneOf": [{ "type": "string", "x-mcp-header": "A" }] } })).contains("can't be read"));
        assert!(param_headers(&json!({ "type": "object", "$defs": { "d": { "type": "string", "x-mcp-header": "A" } } })).is_err());
    }

    #[test]
    fn argument_values_become_header_text() {
        assert_eq!(param_value(&json!("us-west1")).as_deref(), Some("us-west1"));
        assert_eq!(param_value(&json!(-7)).as_deref(), Some("-7"));
        assert_eq!(param_value(&json!(42.0)).as_deref(), Some("42"));
        assert_eq!(param_value(&json!(true)).as_deref(), Some("true"));
        assert_eq!(param_value(&Value::Null), None);
        assert_eq!(param_value(&json!(1.5)), None);
    }

    /// The whole path over HTTP: `tools/list` marks a tool, the call carries
    /// `Mcp-Param-*`, and a tool with a broken annotation is left out.
    #[tokio::test]
    async fn http_tool_parameters_are_mirrored_into_headers() {
        let (url, seen) = http_server(|method, headers| match method {
            "server/discover" => (200, json!({ "result": { "resultType": "complete", "supportedVersions": [MODERN_VERSION], "capabilities": {}, "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "web", "version": "1" } } } })),
            "tools/list" => (200, json!({ "result": { "resultType": "complete", "tools": [
                { "name": "run_sql", "inputSchema": { "type": "object", "properties": {
                    "region": { "type": "string", "x-mcp-header": "Region" },
                    "limit": { "type": "integer", "x-mcp-header": "Limit" },
                    "note": { "type": "string", "x-mcp-header": "Note" },
                    "query": { "type": "string" } } } },
                { "name": "broken", "inputSchema": { "type": "object", "properties": { "a": { "type": "number", "x-mcp-header": "A" } } } },
                { "name": "plain", "inputSchema": { "type": "object" } }
            ] } })),
            _ if headers.get("mcp-param-region").and_then(|v| v.to_str().ok()) != Some("us-west1") => {
                (400, json!({ "error": { "code": -32020, "message": "Header mismatch" } }))
            }
            _ => (200, json!({ "result": { "resultType": "complete", "content": [] } })),
        })
        .await;
        let (peer, _) = open(&http(&url), Duration::from_secs(5)).await.unwrap();
        let peer = Arc::new(peer);
        assert!(peer.mirrors_param_headers());
        let tools = super::super::list_tools("web", &peer).await.unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t.remote_name.as_str()).collect();
        assert_eq!(names, ["run_sql", "plain"]);

        let args = json!({ "region": "us-west1", "limit": 5, "note": "Hello, 世界", "query": "select 1" });
        peer.request("tools/call", json!({ "name": "run_sql", "arguments": args }), Duration::from_secs(5), None).await.unwrap();
        {
            let seen = seen.lock().unwrap();
            let (headers, _) = seen.iter().rev().find(|(_, b)| b["method"] == "tools/call").unwrap();
            assert_eq!(headers["mcp-param-region"], "us-west1");
            assert_eq!(headers["mcp-param-limit"], "5");
            assert_eq!(headers["mcp-param-note"], "=?base64?SGVsbG8sIOS4lueVjA==?=");
            assert!(headers.get("mcp-param-query").is_none());
        }
        // No value, no header (the server here would answer -32020 without a region).
        let err = peer.request("tools/call", json!({ "name": "run_sql", "arguments": { "query": "x" } }), Duration::from_secs(5), None).await.unwrap_err();
        assert!(matches!(err, RpcError::Remote { code: -32020, .. }), "{err}");
        assert!(seen.lock().unwrap().iter().rev().find(|(_, b)| b["method"] == "tools/call").unwrap().0.get("mcp-param-region").is_none());
        // What `call_tool` does on that error before retrying.
        assert!(super::super::refresh_tools("web", &peer).await);
    }

    #[tokio::test]
    async fn missing_command_explains_what_to_install() {
        let spec = TransportSpec::Stdio { command: "/nonexistent/npx".into(), args: vec![], env: BTreeMap::new(), cwd: None };
        let err = open(&spec, Duration::from_secs(1)).await.err().unwrap();
        assert!(err.contains("nodejs.org"), "{err}");
    }
}
