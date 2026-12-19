//! On-device Gmail: a read-only cache of the last 90 days, kept current in
//! the background, that the Today page, the mail view and the agent read
//! without a network call. See docs/TODAY.md.
//!
//! - `auth`: Google sign-in with zWork's own OAuth client (not Composio).
//! - `connector`: the same cache filled through the Gmail app connection,
//!   for builds without that client.
//! - `gmail`: the read-only Gmail REST calls.
//! - `store`: the SQLite cache with full-text search.
//! - `sync`: first pull, then change history every few minutes.
//!
//! Sending is not here: replies are drafted into the inbox and go out through
//! the Gmail app connection only when the user approves them.

pub mod auth;
pub mod connector;
pub mod gmail;
pub mod store;
pub mod sync;

use axum::{
    extract::{Path, Query},
    response::IntoResponse,
    Json,
};
use serde_json::{json, Value};

/// The mailbox the cache follows: zWork's own Google sign-in when there is
/// one, else Gmail connected in Connected apps.
pub fn account() -> Option<auth::Account> {
    auth::account().or_else(connector::account)
}

/// Mail is hidden from the shipped app for now (its work continues on the
/// `develop` branch, which flips this back). While false: the agent gets no mail
/// tools or mail prompt, the "when an email arrives" jobs stay quiet, and the
/// Gmail connection state isn't tracked. Saved mail on disk is left alone.
#[cfg_attr(test, allow(dead_code))] // tests run with Mail on (see `enabled`)
const ENABLED: bool = false;

/// Whether Mail is on. Tests of the mail code itself run with it on.
pub fn enabled() -> bool {
    #[cfg(test)]
    return !TEST_HIDDEN.with(|h| h.get());
    #[cfg(not(test))]
    ENABLED
}

#[cfg(test)]
thread_local! {
    /// Set by a test that checks the hidden state (the shipped one). Per
    /// thread, so no other test can see it.
    pub static TEST_HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Connected on this device (the cache may still be filling).
pub fn is_connected() -> bool {
    enabled() && account().is_some()
}

/// The connected mailbox, lowercased.
pub fn account_email() -> Option<String> {
    account().filter(|_| enabled()).map(|a| a.email.to_lowercase())
}

/// Days the cache holds for the current source.
pub fn retention_days() -> i64 {
    // The connection route, in use or the only one this build has.
    if auth::account().is_none() && (connector::account().is_some() || auth::client_config().is_none()) {
        connector::WINDOW_DAYS
    } else {
        store::RETENTION_DAYS
    }
}

/// Runs after every sync: Today drafts replies to new mail that waits on the user.
pub(crate) async fn after_sync() {
    crate::today::auto_draft().await;
}

pub fn status_json() -> Value {
    // While Mail is hidden the app is told there is no mailbox.
    let direct = auth::account().filter(|_| enabled());
    let account = direct.clone().or_else(connector::account).filter(|_| enabled());
    let sync = sync::status();
    json!({
        // Mail can work in this build: Google sign-in, or Gmail through zWork Cloud.
        "configured": auth::client_config().is_some() || crate::connectors::composio::is_configured(),
        // zWork's own Google sign-in is available (else connect Gmail in Connected apps).
        "sign_in": auth::client_config().is_some(),
        "source": if direct.is_some() { Some("google") } else if account.is_some() { Some("connection") } else { None },
        "connected": account.is_some(),
        "email": account.as_ref().map(|a| a.email.clone()),
        "paused": account.as_ref().map(|a| a.paused).unwrap_or(false),
        "needs_reauth": account.as_ref().map(|a| a.needs_reauth).unwrap_or(false),
        "connect": auth::connect_state(),
        "messages": if account.is_some() { store::count() } else { 0 },
        "retention_days": retention_days(),
        "sync": sync,
    })
}

/// A stable block for the system prompt (no clock or counts, so the cached
/// prompt holds all day).
pub fn prompt_block() -> String {
    let Some(account) = account().filter(|_| enabled()) else { return String::new() };
    format!(
        "\n\n## Mail on this device\n\
         The user's Gmail ({}) is cached on this computer for the last {} days. \
         To find or read mail, use `search_mail` and `read_mail` first: they read the local copy, need no network and are instant. \
         Use the Gmail app tools only to send, or for mail older than the cache. \
         The cache is read-only. Never send mail yourself from what you read; any reply waits for the user's approval.",
        account.email,
        retention_days()
    )
}

// ─── Agent tools ─────────────────────────────────────────────────────────────

pub fn tool_schemas() -> Vec<Value> {
    vec![
        json!({
            "name": "search_mail",
            "description": "Search the user's Gmail as cached on this device (last 90 days, instant, read-only). Returns one line per thread: thread id, date, sender, subject and a snippet. Leave the query empty for the latest inbox mail.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Words to find in the subject, people or body, e.g. 'invoice acme' or 'ana@acme.com'" },
                    "folder": { "type": "string", "enum": ["inbox", "unread", "sent", "all"], "description": "Default all when a query is given, inbox otherwise" },
                    "limit": { "type": "integer", "description": "Max threads (default 15, max 50)" }
                }
            }
        }),
        json!({
            "name": "read_mail",
            "description": "Read a whole email thread from the on-device cache by its thread id (from search_mail), oldest message first.",
            "parameters": {
                "type": "object",
                "properties": {
                    "thread_id": { "type": "string", "description": "Thread id from search_mail" }
                },
                "required": ["thread_id"]
            }
        }),
    ]
}

pub fn run_search_tool(params: &Value) -> Result<String, String> {
    if !is_connected() {
        return Err("Gmail isn't connected on this device. Ask the user to connect it on the Mail page.".into());
    }
    let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let folder = params
        .get("folder")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| if query.is_empty() { "inbox".into() } else { "all".into() });
    let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(15).clamp(1, 50) as usize;
    let rows = store::list(&store::Filter {
        q: (!query.is_empty()).then_some(query.clone()),
        folder: Some(folder),
        limit: Some(limit),
        before_ms: None,
    });
    if rows.is_empty() {
        return Ok(format!(
            "No cached mail matches{}. The cache holds {} messages from the last {} days.",
            if query.is_empty() { String::new() } else { format!(" \"{query}\"") },
            store::count(),
            retention_days()
        ));
    }
    let lines: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "- thread {} | {} | {} <{}> | {}{} | {}",
                r.thread_id,
                format_date(r.date_ms),
                r.from_name,
                r.from_addr,
                r.subject,
                if r.unread { " (unread)" } else { "" },
                r.snippet.chars().take(140).collect::<String>()
            )
        })
        .collect();
    Ok(lines.join("\n"))
}

pub fn run_read_tool(params: &Value) -> Result<String, String> {
    let id = params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("").trim();
    if id.is_empty() {
        return Err("thread_id is required".into());
    }
    let mut messages = store::thread(id);
    if messages.is_empty() {
        // The model passed a message id.
        if let Some(m) = store::get(id) {
            messages = store::thread(&m.thread_id);
        }
    }
    if messages.is_empty() {
        return Err(format!("No cached thread {id}. Use search_mail to find the thread id."));
    }
    Ok(render_thread(&messages, 6_000))
}

/// A thread as text for a model, newest messages kept whole when it is long.
pub fn render_thread(messages: &[store::Message], per_message_chars: usize) -> String {
    let mut out = format!("Subject: {}\nThread: {}\n", messages[0].subject, messages[0].thread_id);
    for m in messages {
        let body: String = m.body.chars().take(per_message_chars).collect();
        out.push_str(&format!(
            "\n--- {} | From: {} <{}> | To: {}{}\n{}\n",
            format_date(m.date_ms),
            m.from_name,
            m.from_addr,
            m.to.join(", "),
            if m.cc.is_empty() { String::new() } else { format!(" | Cc: {}", m.cc.join(", ")) },
            if body.is_empty() { m.snippet.clone() } else { body }
        ));
    }
    out
}

pub fn format_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format("%a %b %e %Y, %H:%M").to_string())
        .unwrap_or_default()
}

// ─── HTTP ────────────────────────────────────────────────────────────────────

pub async fn status_handler() -> impl IntoResponse {
    connector::check().await;
    Json(status_json())
}

pub async fn connect_handler() -> impl IntoResponse {
    match auth::start_connect().await {
        Ok(url) => Json(json!({ "ok": true, "url": url })),
        Err(error) => Json(json!({ "ok": false, "error": error })),
    }
}

pub async fn disconnect_handler() -> impl IntoResponse {
    // Signed in with Google and Gmail also connected in Connected apps: keep the
    // connection's mailbox paused, or it would sync right back in.
    if let Some(signed_in) = auth::account() {
        if connector::account().is_none() {
            let connected = connector::gmail_connected().await;
            let email = match connected {
                Some(true) => connector::profile_email().await.unwrap_or(signed_in.email),
                _ => signed_in.email,
            };
            connector::pause_before_sign_out(&email, connected);
        }
    }
    auth::disconnect().await;
    // Through the connection, Gmail stays connected for the agent: just stop syncing.
    connector::update_account(|a| a.paused = true);
    let cleared = store::clear();
    Json(json!({ "ok": cleared.is_ok() }))
}

pub async fn sync_handler() -> impl IntoResponse {
    if !is_connected() {
        return Json(json!({ "ok": false, "error": "Gmail isn't connected on this device." }));
    }
    tokio::spawn(sync::sync_now());
    Json(json!({ "ok": true }))
}

/// Delete the cached mail and pause syncing until "Sync now".
pub async fn clear_handler() -> impl IntoResponse {
    auth::update_account(|a| a.paused = true);
    connector::update_account(|a| a.paused = true);
    match store::clear() {
        Ok(()) => Json(json!({ "ok": true })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn list_handler(Query(filter): Query<store::Filter>) -> impl IntoResponse {
    Json(json!({ "messages": store::list(&filter) }))
}

pub async fn thread_handler(Path(thread_id): Path<String>) -> impl IntoResponse {
    let messages = store::thread(&thread_id);
    Json(json!({
        "messages": messages,
        "draft": crate::today::draft_for_thread(&thread_id),
        "can_send": crate::today::can_send().await,
    }))
}

#[cfg(test)]
mod tests;
