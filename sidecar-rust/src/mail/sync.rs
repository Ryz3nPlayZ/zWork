//! Keeps the mail cache current: a full pull of the last 90 days the first
//! time, then Gmail's change history every few minutes.

use std::sync::Mutex;

use super::{auth, connector, gmail, store};
use gmail::GmailError;

/// Default time between syncs; `ZWORK_MAIL_SYNC_SECS` overrides it.
const DEFAULT_INTERVAL_SECS: u64 = 300;
/// Messages fetched at once. Each `messages.get` costs 5 of Gmail's 250
/// quota units a second, so 4 in flight stays well inside it.
const CONCURRENCY: usize = 4;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SyncStatus {
    pub running: bool,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
    /// Messages fetched by the last sync.
    pub last_fetched: usize,
}

static STATUS: Mutex<SyncStatus> = Mutex::new(SyncStatus { running: false, last_sync_at: None, last_error: None, last_fetched: 0 });
static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn status() -> SyncStatus {
    let mut s = STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if s.last_sync_at.is_none() {
        s.last_sync_at = store::meta_get("last_sync_at").and_then(|v| v.parse().ok());
    }
    s
}

fn set_status(f: impl FnOnce(&mut SyncStatus)) {
    f(&mut STATUS.lock().unwrap_or_else(|e| e.into_inner()));
}

fn interval() -> std::time::Duration {
    let secs = std::env::var("ZWORK_MAIL_SYNC_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_INTERVAL_SECS)
        .max(30);
    std::time::Duration::from_secs(secs)
}

/// Background loop started at launch. Does nothing until Gmail is connected.
#[allow(dead_code)] // not started while Mail is hidden from the shipped app
pub async fn sync_loop() {
    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
    loop {
        connector::check().await;
        if super::account().is_some_and(|a| !a.paused && !a.needs_reauth) {
            if let Err(e) = sync_once().await {
                tracing::info!("mail sync: {e}");
            }
            super::after_sync().await;
        }
        tokio::time::sleep(interval()).await;
    }
}

/// Sync now (the "Sync now" button, and right after connecting). Resumes a
/// paused cache.
pub async fn sync_now() {
    auth::update_account(|a| a.paused = false);
    connector::update_account(|a| a.paused = false);
    if let Err(e) = sync_once().await {
        tracing::info!("mail sync: {e}");
    }
    super::after_sync().await;
}

pub async fn sync_once() -> Result<usize, String> {
    let Ok(_guard) = RUNNING.try_lock() else {
        return Ok(0);
    };
    set_status(|s| s.running = true);
    let result = run().await;
    let now = chrono::Utc::now().timestamp_millis();
    set_status(|s| {
        s.running = false;
        match &result {
            Ok(n) => {
                s.last_sync_at = Some(now);
                s.last_error = None;
                s.last_fetched = *n;
            }
            Err(e) => s.last_error = Some(e.clone()),
        }
    });
    if let Ok(n) = &result {
        let _ = store::meta_set("last_sync_at", &now.to_string());
        if *n > 0 {
            tracing::info!("mail sync: {n} new, {} cached", store::count());
        }
    }
    result
}

async fn run() -> Result<usize, String> {
    if auth::account().is_none() && connector::account().is_some() {
        return connector::run().await;
    }
    let token = match auth::access_token().await {
        Ok(t) => t,
        Err(e) => return Err(e.to_string()),
    };
    let outcome = match store::meta_get("history_id") {
        Some(start) => match incremental(&token, &start).await {
            Err(GmailError::HistoryGone) => full(&token).await,
            other => other,
        },
        None => full(&token).await,
    };
    match outcome {
        Ok(n) => {
            let _ = store::prune(chrono::Utc::now().timestamp_millis());
            Ok(n)
        }
        Err(GmailError::Unauthorized) => {
            auth::forget_access_token();
            Err("Gmail refused the sign-in; it will retry with a fresh token".into())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Pull everything from the last 90 days that the cache doesn't hold yet.
async fn full(token: &str) -> Result<usize, GmailError> {
    // Read the history id before listing, so nothing that lands mid-pull is
    // missed by the next incremental sync.
    let profile = gmail::profile(token).await?;
    let ids = gmail::list_ids(token, &format!("newer_than:{}d -in:drafts", store::RETENTION_DAYS), store::MAX_MESSAGES).await?;
    let listed = ids.len();
    let missing: Vec<String> = ids.into_iter().filter(|id| !store::has(id)).collect();
    tracing::info!("mail sync: full pass, {listed} messages in range, {} to fetch", missing.len());
    let fetched = fetch_and_store(token, missing).await?;
    let _ = store::meta_set("history_id", &profile.history_id);
    Ok(fetched)
}

async fn incremental(token: &str, start: &str) -> Result<usize, GmailError> {
    let changes = gmail::history(token, start).await?;
    let _ = store::delete(&changes.deleted);
    let deleted: std::collections::HashSet<&String> = changes.deleted.iter().collect();
    for (id, labels) in &changes.relabeled {
        if deleted.contains(id) {
            continue;
        }
        if labels.iter().any(|l| l == "TRASH" || l == "SPAM") {
            let _ = store::delete(std::slice::from_ref(id));
        } else {
            let _ = store::set_labels(id, labels);
        }
    }
    let mut added: Vec<String> = changes.added.into_iter().filter(|id| !deleted.contains(id) && !store::has(id)).collect();
    added.sort();
    added.dedup();
    let fetched = fetch_and_store(token, added).await?;
    let _ = store::meta_set("history_id", &changes.history_id);
    Ok(fetched)
}

async fn fetch_and_store(token: &str, ids: Vec<String>) -> Result<usize, GmailError> {
    use futures_util::stream::{self, StreamExt};
    let mut stored = 0;
    for chunk in ids.chunks(100) {
        let results: Vec<Result<store::Message, GmailError>> = stream::iter(chunk.iter().cloned())
            .map(|id| async move { gmail::get_message(token, &id).await })
            .buffer_unordered(CONCURRENCY)
            .collect()
            .await;
        let mut batch = Vec::with_capacity(results.len());
        for r in results {
            match r {
                Ok(m) if keep(&m) => batch.push(m),
                Ok(_) => {}
                Err(GmailError::Unauthorized) => return Err(GmailError::Unauthorized),
                // A message deleted between the list and the fetch.
                Err(e) => tracing::debug!("mail sync: skipped a message: {e}"),
            }
        }
        stored += store::upsert(&batch).map_err(GmailError::Other)?;
    }
    Ok(stored)
}

/// Drafts, spam and trash stay out of the cache.
pub(super) fn keep(m: &store::Message) -> bool {
    !m.id.is_empty() && !m.labels.iter().any(|l| matches!(l.as_str(), "DRAFT" | "SPAM" | "TRASH"))
}
