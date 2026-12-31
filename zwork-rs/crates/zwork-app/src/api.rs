//! HTTP + SSE clients for the local sidecar (`rwork-backend`) and the cloud API.
//!
//! Mirrors the parts of `app/src/lib/api.ts` and `cloud.ts` the native app uses.

use std::pin::Pin;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use serde_json::{json, Value};

pub const CLOUD_BASE: &str = "https://api.tryzwork.app";
/// The web app, where Stripe sends people back to after checkout or the billing portal.
pub const WEB_APP_BASE: &str = "https://app.tryzwork.app";

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("HTTP {status}: {body}")]
    Status { status: u16, body: String },
    #[error("{0}")]
    Other(String),
}

pub type ApiResult<T> = Result<T, ApiError>;

/// For calls to our own backend on this computer. Never through a proxy, which
/// would be handed the run's token and every chat in plain text.
pub fn local_client() -> reqwest::ClientBuilder {
    reqwest::Client::builder().no_proxy()
}

/// Client for the local sidecar on 127.0.0.1:8787.
#[derive(Clone)]
pub struct Api {
    client: reqwest::Client,
    base: String,
    token: String,
    app_version: String,
}

impl Api {
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Self {
        let client = local_client()
            .connect_timeout(Duration::from_secs(8))
            .build()
            .expect("reqwest client");
        Api {
            client,
            base: base.into(),
            token: token.into(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn apply_headers(&self, rb: reqwest::RequestBuilder, chat_id: Option<&str>, project_id: Option<&str>, run_id: Option<&str>) -> reqwest::RequestBuilder {
        let mut rb = rb
            .header("x-zwork-token", &self.token)
            .header("x-zwork-app-version", &self.app_version)
            .header("x-zwork-os", "desktop");
        if let Some(c) = chat_id {
            rb = rb.header("x-zwork-chat-id", c);
        }
        if let Some(p) = project_id {
            rb = rb.header("x-zwork-project-id", p);
        }
        if let Some(r) = run_id {
            rb = rb.header("x-zwork-run-id", r);
        }
        rb
    }

    async fn send_json(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> ApiResult<Value> {
        Ok(self.send_json_with_headers(method, path, body).await?.1)
    }

    async fn send_json_with_headers(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> ApiResult<(reqwest::header::HeaderMap, Value)> {
        let url = format!("{}{}", self.base, path);
        let mut rb = self.client.request(method, url);
        rb = self.apply_headers(rb, None, None, None);
        if let Some(b) = body {
            rb = rb.json(b);
        }
        let resp = rb.send().await?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(ApiError::Status { status: status.as_u16(), body: text });
        }
        if text.trim().is_empty() {
            return Ok((headers, Value::Null));
        }
        let value = serde_json::from_str(&text).map_err(|e| ApiError::Other(format!("bad JSON from {path}: {e}: {text:.200}")))?;
        Ok((headers, value))
    }

    /// The converter's answer, and how many characters the file couldn't show.
    pub async fn export_document(&self, ext: &str, title: &str, content: &str) -> ApiResult<(Value, usize)> {
        let body = serde_json::json!({ "title": title, "content": content });
        let (headers, answer) = self.send_json_with_headers(reqwest::Method::POST, &format!("/api/export/{ext}"), Some(&body)).await?;
        let missing = headers.get("x-zwork-missing-characters").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
        Ok((answer, missing))
    }

    pub async fn get(&self, path: &str) -> ApiResult<Value> {
        self.send_json(reqwest::Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: Value) -> ApiResult<Value> {
        self.send_json(reqwest::Method::POST, path, Some(&body)).await
    }

    pub async fn put(&self, path: &str, body: Value) -> ApiResult<Value> {
        self.send_json(reqwest::Method::PUT, path, Some(&body)).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> ApiResult<Value> {
        self.send_json(reqwest::Method::PATCH, path, Some(&body)).await
    }

    pub async fn delete(&self, path: &str) -> ApiResult<Value> {
        self.send_json(reqwest::Method::DELETE, path, None).await
    }

    /// POST with a JSON body, answer as raw bytes (a picture from `/api/files/output-image`).
    pub async fn post_bytes(&self, path: &str, body: Value) -> ApiResult<Vec<u8>> {
        self.bytes(self.client.post(format!("{}{}", self.base, path)).json(&body)).await
    }

    /// GET, answer as raw bytes (a picture from `/api/page-picture`).
    pub async fn get_bytes(&self, path: &str) -> ApiResult<Vec<u8>> {
        self.bytes(self.client.get(format!("{}{}", self.base, path))).await
    }

    async fn bytes(&self, rb: reqwest::RequestBuilder) -> ApiResult<Vec<u8>> {
        let resp = self.apply_headers(rb, None, None, None).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ApiError::Status { status: status.as_u16(), body: resp.text().await.unwrap_or_default() });
        }
        Ok(resp.bytes().await?.to_vec())
    }

    pub async fn health(&self) -> bool {
        matches!(self.get("/api/health").await, Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(true))
    }

    // --- chat ---

    pub async fn list_chats(&self) -> ApiResult<Value> {
        self.get("/api/chats").await
    }

    pub async fn get_chat(&self, id: &str) -> ApiResult<Value> {
        self.get(&format!("/api/chats/{id}")).await
    }

    pub async fn create_chat(&self, title: Option<&str>, model: Option<&str>, project_id: Option<&str>) -> ApiResult<Value> {
        let mut body = json!({});
        if let Some(t) = title {
            body["title"] = json!(t);
        }
        if let Some(m) = model {
            body["model"] = json!(m);
        }
        if let Some(p) = project_id {
            body["project_id"] = json!(p);
        }
        self.post("/api/chats", body).await
    }

    pub async fn rename_chat(&self, id: &str, title: &str) -> ApiResult<Value> {
        self.patch(&format!("/api/chats/{id}"), json!({ "title": title })).await
    }

    pub async fn delete_chat(&self, id: &str) -> ApiResult<Value> {
        self.delete(&format!("/api/chats/{id}")).await
    }

    pub async fn stop_chat(&self, id: &str) -> ApiResult<Value> {
        self.post(&format!("/api/chats/{id}/stop"), json!({})).await
    }

    /// Copies the chat up to (and including) `message_id` into a new chat.
    pub async fn fork_chat(&self, id: &str, message_id: &str) -> ApiResult<Value> {
        self.post(
            &format!("/api/chats/{id}/fork"),
            json!({ "at_message_id": message_id, "before": false }),
        )
        .await
    }

    /// Edit rollback: drops a user message and everything after it. `user_index`
    /// and `text` find it when the app's id isn't the stored one.
    pub async fn rewind_message(&self, id: &str, message_id: &str, user_index: usize, text: &str) -> ApiResult<Value> {
        self.post(
            &format!("/api/chats/{id}/messages/{message_id}/rewind"),
            json!({ "user_index": user_index, "text": text }),
        )
        .await
    }

    /// Regenerate: keeps the user message and drops every reply after it.
    pub async fn truncate_message(&self, id: &str, message_id: &str, content: &str) -> ApiResult<Value> {
        self.post(
            &format!("/api/chats/{id}/messages/{message_id}/truncate"),
            json!({ "content": content }),
        )
        .await
    }

    /// Fire-and-forget telemetry event (the backend respects the opt-out).
    pub async fn telemetry_event(&self, event: &str, properties: Value) -> ApiResult<Value> {
        self.post("/api/telemetry/event", json!({ "event": event, "properties": properties }))
            .await
    }

    pub async fn answer_question(&self, chat_id: &str, question_id: Option<&str>, answer: &str) -> ApiResult<Value> {
        let mut body = json!({ "answer": answer });
        if let Some(q) = question_id {
            body["question_id"] = json!(q);
        }
        self.post(&format!("/api/chats/{chat_id}/answer-question"), body).await
    }

    pub async fn resolve_gate(&self, chat_id: &str, gate_id: &str, approve: bool) -> ApiResult<Value> {
        let action = if approve { "approve" } else { "reject" };
        self.post(&format!("/api/chats/{chat_id}/gate/{gate_id}/{action}"), json!({})).await
    }

    pub async fn answer_card(&self, chat_id: &str, card_id: &str, value: &str) -> ApiResult<Value> {
        self.post(&format!("/api/chats/{chat_id}/cards/{card_id}"), json!({ "value": value })).await
    }

    /// Opens `POST /api/chat/stream` and returns an SSE reader.
    pub async fn open_chat_stream(&self, body: Value) -> ApiResult<SseStream> {
        let chat_id = body.get("chat_id").and_then(Value::as_str).map(str::to_string);
        let project_id = body.get("project_id").and_then(Value::as_str).map(str::to_string);
        let run_id = body.get("run_id").and_then(Value::as_str).map(str::to_string);
        let url = format!("{}/api/chat/stream", self.base);
        let mut rb = self.client.post(url).json(&body);
        rb = self.apply_headers(rb, chat_id.as_deref(), project_id.as_deref(), run_id.as_deref());
        let resp = rb.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(ApiError::Status { status: status.as_u16(), body: text });
        }
        Ok(SseStream::new(resp))
    }

    /// POST with a JSON body and read the answer as SSE (`/api/ollama/pull` progress).
    pub async fn open_post_stream(&self, path: &str, body: Value) -> ApiResult<SseStream> {
        let rb = self.apply_headers(self.client.post(format!("{}{}", self.base, path)).json(&body), None, None, None);
        let resp = rb.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(ApiError::Status { status: status.as_u16(), body: text });
        }
        Ok(SseStream::new(resp))
    }

    /// Re-attaches to a live run from a bus position (`GET /api/chats/:id/run/live?after=N`).
    pub async fn open_live_stream(&self, chat_id: &str, after: Option<i64>) -> ApiResult<SseStream> {
        let url = match after {
            Some(a) => format!("{}/api/chats/{chat_id}/run/live?after={a}", self.base),
            None => format!("{}/api/chats/{chat_id}/run/live", self.base),
        };
        let rb = self.apply_headers(self.client.get(url), Some(chat_id), None, None);
        let resp = rb.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(ApiError::Status { status: status.as_u16(), body: text });
        }
        Ok(SseStream::new(resp))
    }

    // --- settings / providers / onboarding ---

    pub async fn settings(&self) -> ApiResult<Value> {
        self.get("/api/settings").await
    }

    pub async fn put_settings(&self, patch: Value) -> ApiResult<Value> {
        self.put("/api/settings", patch).await
    }

    pub async fn providers(&self) -> ApiResult<Value> {
        self.get("/api/providers").await
    }

    pub async fn provider_catalog(&self) -> ApiResult<Value> {
        self.get("/api/providers/catalog").await
    }

    pub async fn custom_models(&self) -> ApiResult<Value> {
        self.get("/api/custom-models").await
    }

    pub async fn upsert_custom_model(&self, body: Value) -> ApiResult<Value> {
        self.post("/api/custom-models", body).await
    }

    pub async fn delete_custom_model(&self, id: &str) -> ApiResult<Value> {
        self.delete(&format!("/api/custom-models/{id}")).await
    }

    pub async fn onboard_status(&self) -> ApiResult<Value> {
        self.get("/api/onboard/status").await
    }

    pub async fn onboard_complete(&self, payload: Value) -> ApiResult<Value> {
        self.post("/api/onboard/complete", payload).await
    }

    pub async fn onboard_skip(&self) -> ApiResult<Value> {
        self.post("/api/onboard/skip", json!({})).await
    }

    pub async fn usage_month(&self) -> ApiResult<Value> {
        self.get("/api/usage/month").await
    }

    pub async fn me(&self) -> ApiResult<Value> {
        self.get("/api/me").await
    }

    pub async fn commands(&self) -> ApiResult<Value> {
        self.get("/api/commands").await
    }

    pub async fn list_projects(&self) -> ApiResult<Value> {
        self.get("/api/projects").await
    }

    // --- motes (always-on helpers) ---

    pub async fn list_motes(&self) -> ApiResult<Value> {
        self.get("/api/motes").await
    }

    pub async fn save_mote(&self, body: Value) -> ApiResult<Value> {
        self.post("/api/motes/save", body).await
    }

    pub async fn pause_mote(&self, body: Value) -> ApiResult<Value> {
        self.post("/api/motes/pause", body).await
    }

    pub async fn delete_mote(&self, body: Value) -> ApiResult<Value> {
        self.post("/api/motes/delete", body).await
    }

    /// Creates a project; empty `description` is sent as "". The backend picks
    /// the default folder (Documents/zWork/<name>) when no folder is passed.
    pub async fn create_project(&self, name: &str, description: &str) -> ApiResult<Value> {
        self.post("/api/projects", json!({ "name": name, "description": description })).await
    }

    // --- dictation (local whisper on the sidecar) ---

    pub async fn dictation_status(&self) -> ApiResult<Value> {
        self.get("/api/dictation/status").await
    }

    pub async fn warm_dictation(&self) -> ApiResult<Value> {
        self.post("/api/dictation/warm", json!({})).await
    }

    /// Sends 16 kHz mono PCM16 LE samples to the local whisper model.
    pub async fn transcribe_dictation(&self, pcm: &[u8], lang: &str) -> ApiResult<Value> {
        self.post_pcm(&format!("/api/dictation/transcribe?lang={}", urlencode(lang)), pcm).await
    }

    /// Appends 16 kHz mono PCM16 LE microphone samples to a meeting recording.
    pub async fn send_meeting_audio(&self, id: &str, pcm: &[u8]) -> ApiResult<Value> {
        self.post_pcm(&format!("/api/meetings/{id}/audio"), pcm).await
    }

    async fn post_pcm(&self, path: &str, pcm: &[u8]) -> ApiResult<Value> {
        let url = format!("{}{path}", self.base);
        let mut rb = self
            .client
            .post(url)
            .header("content-type", "application/octet-stream")
            .body(pcm.to_vec());
        rb = self.apply_headers(rb, None, None, None);
        let resp = rb.send().await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(ApiError::Status { status: status.as_u16(), body: text });
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| ApiError::Other(format!("bad JSON from {path}: {e}: {text:.200}")))
    }

    pub async fn list_schedules(&self) -> ApiResult<Value> {
        self.get("/api/schedules").await
    }

    pub async fn list_inbox(&self) -> ApiResult<Value> {
        self.get("/api/inbox").await
    }

    pub async fn list_today(&self) -> ApiResult<Value> {
        self.get("/api/today").await
    }

    // --- connectors: MCP servers ---

    pub async fn mcp_servers(&self) -> ApiResult<Value> {
        self.get("/api/mcp/servers").await
    }

    /// Adds or replaces servers: `{name, config}` or `{paste}`. Connects before replying.
    pub async fn mcp_add(&self, body: Value) -> ApiResult<Value> {
        self.post("/api/mcp/servers", body).await
    }

    pub async fn mcp_remove(&self, name: &str) -> ApiResult<Value> {
        self.delete(&format!("/api/mcp/servers/{}", urlencode(name))).await
    }

    pub async fn mcp_set_enabled(&self, name: &str, enabled: bool) -> ApiResult<Value> {
        self.post(&format!("/api/mcp/servers/{}/enabled", urlencode(name)), json!({ "enabled": enabled })).await
    }

    pub async fn mcp_connect(&self, name: &str) -> ApiResult<Value> {
        self.post(&format!("/api/mcp/servers/{}/connect", urlencode(name)), json!({})).await
    }

    /// Servers set up in other apps (Claude, Cursor, VS Code, …).
    pub async fn mcp_discover(&self) -> ApiResult<Value> {
        self.get("/api/mcp/discover").await
    }

    pub async fn mcp_import(&self, source: &str, names: &[String]) -> ApiResult<Value> {
        self.post("/api/mcp/import", json!({ "source": source, "names": names })).await
    }

    // --- connectors: Composio apps ---

    pub async fn composio_status(&self) -> ApiResult<Value> {
        self.get("/api/composio/status").await
    }

    pub async fn composio_accounts(&self) -> ApiResult<Value> {
        self.get("/api/composio/accounts").await
    }

    pub async fn composio_apps(&self) -> ApiResult<Value> {
        self.get("/api/composio/apps").await
    }

    pub async fn composio_catalog(&self) -> ApiResult<Value> {
        self.get("/api/composio/catalog").await
    }

    /// Returns `{url}`: the sign-in page to open in the browser.
    pub async fn composio_connect(&self, app: &str) -> ApiResult<Value> {
        self.post("/api/composio/connect", json!({ "app": app })).await
    }

    pub async fn composio_disconnect(&self, app: &str) -> ApiResult<Value> {
        self.post("/api/composio/disconnect", json!({ "app": app })).await
    }

    pub async fn list_notes(&self, q: &str) -> ApiResult<Value> {
        if q.is_empty() {
            self.get("/api/notes").await
        } else {
            self.get(&format!("/api/notes?q={}", urlencode(q))).await
        }
    }
}

/// Minimal percent-encoding for query values.
pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Incremental SSE reader over a response body. Handles `data:` lines separated
/// by blank lines (both `\n\n` and `\r\n\r\n`).
pub struct SseStream {
    body: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
    buf: String,
    pending: std::collections::VecDeque<Value>,
    done: bool,
}

impl SseStream {
    fn new(resp: reqwest::Response) -> Self {
        SseStream {
            body: Box::pin(resp.bytes_stream()),
            buf: String::new(),
            pending: std::collections::VecDeque::new(),
            done: false,
        }
    }

    fn take_frame(&mut self) -> Option<String> {
        // Normalize CRLF once so frame splitting is uniform.
        if self.buf.contains('\r') {
            self.buf = self.buf.replace("\r\n", "\n").replace('\r', "\n");
        }
        let idx = self.buf.find("\n\n")?;
        let frame = self.buf[..idx].to_string();
        self.buf.drain(..idx + 2);
        Some(frame)
    }

    fn parse_into_pending(&mut self) {
        let mut frames = Vec::new();
        while let Some(frame) = self.take_frame() {
            frames.push(frame);
        }
        for frame in frames {
            for line in frame.split('\n') {
                let Some(data) = line.strip_prefix("data:") else { continue };
                let data = data.trim();
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    self.pending.push_back(v);
                }
            }
        }
    }

    /// Returns the next parsed SSE event, or `None` when the stream ends.
    pub async fn next_event(&mut self) -> Option<Value> {
        loop {
            self.parse_into_pending();
            if let Some(v) = self.pending.pop_front() {
                return Some(v);
            }
            if self.done {
                // Flush a trailing frame without a final blank line.
                if !self.buf.trim().is_empty() {
                    let frame = std::mem::take(&mut self.buf);
                    for line in frame.split('\n') {
                        if let Some(data) = line.strip_prefix("data:") {
                            let data = data.trim();
                            if let Ok(v) = serde_json::from_str::<Value>(data) {
                                return Some(v);
                            }
                        }
                    }
                }
                return None;
            }
            match self.body.next().await {
                Some(Ok(chunk)) => {
                    self.buf.push_str(&String::from_utf8_lossy(&chunk));
                }
                Some(Err(_)) | None => {
                    self.done = true;
                }
            }
        }
    }
}

// --- Cloud API (accounts / sessions) ---

#[derive(Clone)]
pub struct CloudApi {
    client: reqwest::Client,
    base: String,
}

impl CloudApi {
    pub fn new() -> Self {
        let client = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build().expect("reqwest client");
        // Test builds can talk to a stand-in, the same one as the backend's.
        let stand_in = std::env::var("ZWORK_CLOUD_API_BASE").ok().filter(|b| cfg!(debug_assertions) && !b.is_empty());
        CloudApi { client, base: stand_in.unwrap_or_else(|| CLOUD_BASE.to_string()) }
    }

    pub fn with_base(base: impl Into<String>) -> Self {
        let mut c = Self::new();
        c.base = base.into();
        c
    }

    async fn call(&self, method: reqwest::Method, path: &str, bearer: Option<&str>, body: Option<Value>) -> ApiResult<Value> {
        let url = format!("{}{}", self.base, path);
        let mut rb = self.client.request(method, url);
        if let Some(t) = bearer {
            rb = rb.header("authorization", format!("Bearer {t}"));
        }
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let resp = rb.send().await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(ApiError::Status { status: status.as_u16(), body: text });
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| ApiError::Other(format!("bad cloud JSON: {e}")))
    }

    pub async fn session(&self, token: &str) -> ApiResult<Value> {
        self.call(reqwest::Method::GET, "/api/session", Some(token), None).await
    }

    pub async fn analytics_summary(&self, token: &str) -> ApiResult<Value> {
        self.call(reqwest::Method::GET, "/api/analytics/summary", Some(token), None).await
    }

    pub async fn exchange_code(&self, code: &str) -> ApiResult<Value> {
        self.call(reqwest::Method::POST, "/api/desktop/auth/exchange", None, Some(json!({ "code": code }))).await
    }

    pub async fn logout(&self, token: &str) -> ApiResult<Value> {
        self.call(reqwest::Method::POST, "/api/desktop/auth/logout", Some(token), Some(json!({}))).await
    }

    /// Ends the plan and removes the account and everything our server holds about it.
    pub async fn delete_account(&self, token: &str, email: &str) -> ApiResult<Value> {
        self.call(reqwest::Method::POST, "/api/account/delete", Some(token), Some(json!({ "email": email }))).await
    }

    /// Stripe checkout for a plan; the answer's `url` opens in the browser (cloud.ts createBillingCheckoutSession).
    pub async fn billing_checkout(&self, token: &str, tier: &str, annual: bool) -> ApiResult<Value> {
        let body = json!({ "annual": annual, "tier": tier, "success_url": format!("{WEB_APP_BASE}/billing/success?from=desktop"), "cancel_url": format!("{WEB_APP_BASE}/billing/cancel?from=desktop") });
        self.call(reqwest::Method::POST, "/api/billing/checkout", Some(token), Some(body)).await
    }

    /// Stripe's billing portal (change or cancel the plan, card, invoices); the answer's `url` opens in the browser.
    pub async fn billing_portal(&self, token: &str) -> ApiResult<Value> {
        self.call(reqwest::Method::POST, "/api/billing/portal", Some(token), Some(json!({ "return_url": format!("{WEB_APP_BASE}/billing/portal-return?from=desktop") }))).await
    }

    /// Records that the account read the notice about the team models (cloud.ts acceptTeamNotice).
    pub async fn team_accept(&self, token: &str) -> ApiResult<Value> {
        self.call(reqwest::Method::POST, "/api/team/accept", Some(token), None).await
    }

    pub async fn redeem(&self, code: &str, token: Option<&str>) -> ApiResult<Value> {
        let path = if code.starts_with("team-") { "/api/team/redeem" } else { "/api/dev/redeem-coupon" };
        self.call(reqwest::Method::POST, path, token, Some(json!({ "code": code }))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Answers every request with `{"from":"<name>"}`.
    async fn server(name: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let _ = s.read(&mut [0u8; 4096]).await;
                let body = format!("{{\"from\":\"{name}\"}}");
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn calls_to_our_backend_skip_the_proxy() {
        let (backend, proxy) = (server("backend").await, server("proxy").await);
        let names = ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "NO_PROXY", "no_proxy"];
        let before = names.map(std::env::var_os);
        names[..3].iter().for_each(|n| std::env::set_var(n, &proxy));
        names[3..].iter().for_each(|n| std::env::remove_var(n));
        let api = Api::new(backend.clone(), "token");
        let plain = reqwest::Client::new();
        for (n, v) in names.iter().zip(before) {
            v.map_or_else(|| std::env::remove_var(n), |v| std::env::set_var(n, v));
        }
        let through = plain.get(format!("{backend}/api/health")).send().await.unwrap().text().await.unwrap();
        assert!(through.contains("proxy"), "the test's proxy settings had no effect");
        assert_eq!(api.get("/api/health").await.unwrap()["from"], "backend");
    }
}
