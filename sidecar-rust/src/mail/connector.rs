//! The mail cache filled through the Gmail app connection (Connected apps,
//! via zWork Cloud) instead of zWork's own Google sign-in, for builds that
//! have no Google client. Same cache, same tools; only the source differs.
//!
//! Composio has no change-history call we can count on, so this polls: the
//! last 2 days every sync (new mail, read and archive changes), and the whole
//! window once a day, which also drops mail deleted in Gmail.

use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{auth::Account, gmail, store};
use crate::connectors::composio;

/// Days kept through the connection: fewer calls than the direct route's 90.
pub const WINDOW_DAYS: i64 = 30;
const RECENT_DAYS: i64 = 2;
const FULL_EVERY_MS: i64 = 24 * 3600 * 1000;
const PAGE: u32 = 50;

fn account_path() -> std::path::PathBuf {
    let dir = crate::paths::home_dir().join("mail");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("connection.json")
}

/// The mailbox synced through the connection, once its address is known.
pub fn account() -> Option<Account> {
    serde_json::from_str(&std::fs::read_to_string(account_path()).ok()?).ok()
}

fn save(a: &Account) {
    if let Ok(text) = serde_json::to_string_pretty(a) {
        let _ = crate::paths::replace_file(&account_path(), text.as_bytes());
    }
}

pub fn update_account(f: impl FnOnce(&mut Account)) {
    if let Some(mut a) = account() {
        f(&mut a);
        save(&a);
    }
}

/// Before the Google sign-in is disconnected: when Gmail is also connected in
/// Connected apps, note that mailbox as paused, or `check` would start
/// syncing it through the connection right away and refill the cache.
pub fn pause_before_sign_out(email: &str, connected: Option<bool>) {
    if account().is_none() && connected == Some(true) {
        save(&Account { email: email.to_string(), connected_at: chrono::Utc::now().timestamp_millis(), paused: true, ..Default::default() });
    }
}

/// Stop syncing through the connection and delete its copy of the mail.
pub fn forget() {
    let _ = std::fs::remove_file(account_path());
    let _ = store::clear();
}

static CHECKED: Mutex<Option<(Instant, Option<bool>)>> = Mutex::new(None);

/// Whether Gmail is connected in Connected apps; `None` when zWork Cloud
/// couldn't be asked (signed out or offline), so callers never delete the
/// cache on a network blip. Remembered for a minute, or until Connected apps
/// asks for the status again (so connecting there shows up in Mail at once).
pub async fn gmail_connected() -> Option<bool> {
    if !composio::is_configured() {
        return None;
    }
    if let Some((at, v)) = *CHECKED.lock().unwrap_or_else(|e| e.into_inner()) {
        if at.elapsed() < Duration::from_secs(60) {
            return v;
        }
    }
    remember(&composio::status().await)
}

/// Note what a Composio status answer says about Gmail.
pub fn remember(status: &Value) -> Option<bool> {
    let v = status["available"].as_bool().unwrap_or(false).then(|| {
        status["connected_apps"].as_array().into_iter().flatten().any(|a| a.as_str().is_some_and(|a| a.eq_ignore_ascii_case("gmail")))
    });
    *CHECKED.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), v));
    v
}

/// Bring the connection's state in line with Connected apps: start using a
/// newly connected Gmail (reads its address), or forget a disconnected one.
/// Does nothing while zWork's own Google sign-in is in use.
pub async fn check() {
    if super::auth::account().is_some() {
        return;
    }
    match gmail_connected().await {
        Some(true) if account().is_none() => match profile_email().await {
            Ok(email) => {
                save(&Account { email, connected_at: chrono::Utc::now().timestamp_millis(), ..Default::default() });
                tokio::spawn(super::sync::sync_now());
            }
            Err(e) => tracing::info!("mail via connection: couldn't read the Gmail address: {e}"),
        },
        Some(false) if account().is_some() => {
            tracing::info!("mail via connection: Gmail was disconnected; deleting the local copy");
            forget();
        }
        _ => {}
    }
}

pub async fn profile_email() -> Result<String, String> {
    let v = composio::execute_raw("GMAIL_GET_PROFILE", json!({ "user_id": "me" })).await?;
    let email = v["emailAddress"].as_str().or_else(|| v["response_data"]["emailAddress"].as_str()).unwrap_or("").trim().to_lowercase();
    if email.is_empty() {
        return Err("no address in the answer".into());
    }
    Ok(email)
}

/// One sync through the connection. Returns how many messages were stored.
pub async fn run() -> Result<usize, String> {
    let now = chrono::Utc::now().timestamp_millis();
    let last_full = store::meta_get("connection_full_at").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let full = now - last_full > FULL_EVERY_MS;
    let days = if full { WINDOW_DAYS } else { RECENT_DAYS };
    let (stored, seen) = fetch(&format!("newer_than:{days}d -in:drafts -in:spam -in:trash")).await?;
    if full {
        // Whatever the cache holds in the window that Gmail no longer listed was deleted there.
        let cutoff = now - WINDOW_DAYS * 86_400_000;
        let gone: Vec<String> =
            store::since_without_body(cutoff, store::MAX_MESSAGES).into_iter().map(|m| m.id).filter(|id| !seen.contains(id)).collect();
        let _ = store::delete(&gone);
        let _ = store::meta_set("connection_full_at", &now.to_string());
    }
    // prune keeps the direct route's 90 days; shift its clock so it keeps this window instead.
    let _ = store::prune(now + (store::RETENTION_DAYS - WINDOW_DAYS) * 86_400_000);
    Ok(stored)
}

/// Every message matching a Gmail search, a page at a time, into the cache.
async fn fetch(q: &str) -> Result<(usize, std::collections::HashSet<String>), String> {
    let mut seen = std::collections::HashSet::new();
    let mut stored = 0;
    let mut page: Option<String> = None;
    loop {
        let mut params = json!({ "user_id": "me", "query": q, "max_results": PAGE, "include_payload": true, "verbose": true });
        if let Some(p) = &page {
            params["page_token"] = json!(p);
        }
        let v = composio::execute_raw("GMAIL_FETCH_EMAILS", params).await?;
        let batch: Vec<store::Message> = v["messages"].as_array().into_iter().flatten().map(to_message).filter(|m| !m.id.is_empty()).collect();
        seen.extend(batch.iter().map(|m| m.id.clone()));
        // Disconnected or cleared while this page was on its way: don't refill the cache.
        if !account().is_some_and(|a| !a.paused) {
            break;
        }
        let keep: Vec<store::Message> = batch.into_iter().filter(super::sync::keep).collect();
        stored += store::upsert(&keep)?;
        page = v["nextPageToken"].as_str().filter(|p| !p.is_empty()).map(str::to_string);
        if page.is_none() || seen.len() >= store::MAX_MESSAGES {
            break;
        }
    }
    Ok((stored, seen))
}

/// One message as the connection returns it. It carries Gmail's own payload
/// (headers and body parts) beside flattened fields; read the payload when
/// present and fill gaps from the flat fields.
pub fn to_message(v: &Value) -> store::Message {
    let mut m = gmail::parse_message(v);
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    if m.id.is_empty() {
        m.id = s("messageId");
    }
    if m.thread_id.is_empty() {
        m.thread_id = s("threadId");
    }
    if m.date_ms == 0 {
        m.date_ms = chrono::DateTime::parse_from_rfc3339(&s("messageTimestamp")).map(|d| d.timestamp_millis()).unwrap_or(0);
    }
    if m.subject.is_empty() {
        m.subject = s("subject");
    }
    if m.from_addr.is_empty() {
        (m.from_name, m.from_addr) = gmail::parse_address(&s("sender"));
    }
    if m.to.is_empty() {
        m.to = gmail::split_addresses(&s("to"));
    }
    if m.body.is_empty() {
        m.body = s("messageText");
    }
    if m.snippet.is_empty() {
        let preview = v["preview"]["body"].as_str().map(str::to_string).unwrap_or_else(|| m.body.chars().take(200).collect());
        m.snippet = preview.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if m.labels.is_empty() {
        m.labels = v["labelIds"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(str::to_string)).collect();
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_out_with_gmail_also_connected_leaves_it_paused() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("ZWORK_HOME");
        let home = std::env::temp_dir().join(format!("zwork-conn-pause-{}", uuid::Uuid::new_v4()));
        std::env::set_var("ZWORK_HOME", &home);

        // Not connected, or zWork Cloud couldn't be asked: nothing is noted.
        pause_before_sign_out("me@example.com", Some(false));
        pause_before_sign_out("me@example.com", None);
        assert!(account().is_none());
        // Connected: the mailbox is noted as paused, so `check` leaves it alone
        // and the sync loop skips it.
        pause_before_sign_out("me@example.com", Some(true));
        let a = account().expect("noted");
        assert!(a.paused);
        assert_eq!(a.email, "me@example.com");
        // An existing connection keeps its own state.
        update_account(|a| a.paused = false);
        pause_before_sign_out("other@example.com", Some(true));
        assert_eq!(account().unwrap().email, "me@example.com");

        match prev {
            Some(v) => std::env::set_var("ZWORK_HOME", v),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn reads_a_connection_message_with_or_without_gmails_payload() {
        let flat = json!({
            "messageId": "m1", "threadId": "t1", "messageTimestamp": "2026-12-01T10:00:00Z",
            "labelIds": ["INBOX", "UNREAD"], "subject": "Lunch?", "sender": "Ana Diaz <Ana@acme.com>",
            "to": "me@example.com, \"Bo, B\" <bo@x.com>", "messageText": "Free at noon?", "preview": { "body": "Free at noon?" }
        });
        let m = to_message(&flat);
        assert_eq!((m.id.as_str(), m.thread_id.as_str(), m.subject.as_str()), ("m1", "t1", "Lunch?"));
        assert_eq!((m.from_name.as_str(), m.from_addr.as_str()), ("Ana Diaz", "ana@acme.com"));
        assert_eq!(m.to, vec!["me@example.com", "bo@x.com"]);
        assert_eq!(m.body, "Free at noon?");
        assert_eq!(m.date_ms, 1_796_119_200_000);
        assert!(m.has_label("UNREAD"));

        let mut with_payload = flat.clone();
        with_payload["payload"] = json!({ "mimeType": "text/plain", "headers": [
            { "name": "Subject", "value": "From headers" }, { "name": "Message-ID", "value": "<x@acme>" }
        ], "body": { "data": "SGk" } });
        let m = to_message(&with_payload);
        assert_eq!((m.subject.as_str(), m.body.as_str(), m.message_id_header.as_str()), ("From headers", "Hi", "<x@acme>"));
        assert_eq!(m.from_addr, "ana@acme.com");
    }
}
