use serde::{Deserialize, Serialize};
use std::fs;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::paths::inbox_path;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn uid() -> String {
    Uuid::new_v4().simple().to_string()
}

// ─── Data Structures ──────────────────────────────────────────────────────────

/// A message the agent pushes to the user unprompted. This is the agent's
/// outbound channel — distinct from chat (where the user initiates). Items are
/// created by scheduled-task runs (summaries, flags, questions, errors) or by
/// `post_to_inbox` tool calls from interactive chats.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct InboxItem {
    pub id: String,
    /// The scheduled task that produced this, if any. `None` for items posted
    /// from interactive chat or manually.
    #[serde(default)]
    pub task_id: Option<String>,
    /// The run's automation chat id, so the UI can deep-link into the transcript.
    #[serde(default)]
    pub chat_id: Option<String>,
    /// `"summary"` | `"flag"` | `"question"` | `"error"` | `"approval"`
    #[serde(default = "default_kind")]
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub created_at: u64,
    #[serde(default)]
    pub read: bool,
    /// An app action a scheduled run wanted to take. Nobody was there to ask,
    /// so it waits here and only runs if the user approves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_action: Option<PendingAction>,
    /// Finished files the item is about; the inbox offers to open them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// When the user acted on it or marked it done; it then shows under Done
    /// instead of the Inbox. `None` while it still needs a look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_at: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PendingAction {
    pub tool: String,
    pub params: serde_json::Value,
}

fn default_kind() -> String { "summary".to_string() }

#[derive(Serialize, Deserialize, Default)]
struct InboxStoreData {
    #[serde(default)]
    items: Vec<InboxItem>,
}

// ─── Persistence ──────────────────────────────────────────────────────────────

/// Every write is load-modify-save of one file; serialise them so a scheduled
/// run posting while the user marks items read can't drop either change.
fn write_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn load_data() -> InboxStoreData {
    let p = inbox_path();
    if !p.exists() {
        return InboxStoreData::default();
    }
    let content = match fs::read_to_string(&p) {
        Ok(c) => c,
        Err(_) => return InboxStoreData::default(),
    };
    serde_json::from_str(&content).unwrap_or_default()
}

fn save_data(data: &InboxStoreData) {
    let p = inbox_path();
    if let Ok(content) = serde_json::to_string_pretty(data) {
        if let Err(e) = crate::paths::replace_file(&p, content.as_bytes()) {
            tracing::warn!("could not save {}: {e}", p.display());
        }
    }
}

// ─── CRUD ─────────────────────────────────────────────────────────────────────

/// All items, newest first. If `unread_only` is true, only unread items.
pub fn get_all(unread_only: bool) -> Vec<InboxItem> {
    let mut items = load_data().items;
    if unread_only {
        items.retain(|i| !i.read);
    }
    items.sort_by_key(|i| std::cmp::Reverse(i.created_at));
    items
}

#[derive(Default)]
pub struct CreateParams {
    pub task_id: Option<String>,
    pub chat_id: Option<String>,
    pub kind: Option<String>,
    pub title: String,
    pub body: Option<String>,
    pub pending_action: Option<PendingAction>,
    pub files: Vec<String>,
}

pub fn create(p: CreateParams) -> InboxItem {
    let _guard = write_lock();
    let mut data = load_data();
    // A model retrying a denied send must not queue the same email twice. One
    // the user already turned down (done) doesn't count: that would hide it.
    if let Some(pending) = &p.pending_action {
        if let Some(existing) = data.items.iter().find(|i| i.done_at.is_none() && i.pending_action.as_ref() == Some(pending)) {
            return existing.clone();
        }
    }
    let item = InboxItem {
        id: uid(),
        task_id: p.task_id,
        chat_id: p.chat_id,
        kind: p.kind.unwrap_or_else(default_kind),
        title: p.title,
        body: p.body.unwrap_or_default(),
        created_at: now_ms(),
        read: false,
        pending_action: p.pending_action,
        files: p.files,
        done_at: None,
    };
    data.items.push(item.clone());
    save_data(&data);
    item
}

/// The standing yes this waiting action could become: only for a job the clock
/// starts, and only for an action `standing` knows how to limit.
pub fn standing_offer(item: &InboxItem) -> Option<crate::standing::StandingYes> {
    let action = item.pending_action.as_ref()?;
    crate::schedulestore::get(item.task_id.as_deref()?).filter(|t| t.trigger_type == "time")?;
    crate::standing::offer(&action.tool, &action.params)
}

pub fn get(item_id: &str) -> Option<InboxItem> {
    load_data().items.into_iter().find(|i| i.id == item_id)
}

/// Claim an item's waiting action. Clearing it under the lock is what stops a
/// double click sending the same email twice.
pub fn take_pending(item_id: &str) -> Option<PendingAction> {
    let _guard = write_lock();
    let mut data = load_data();
    let action = data.items.iter_mut().find(|i| i.id == item_id)?.pending_action.take()?;
    save_data(&data);
    Some(action)
}

/// Put a claimed action back after it failed, so the user can try again.
pub fn restore_pending(item_id: &str, action: PendingAction) {
    let _guard = write_lock();
    let mut data = load_data();
    if let Some(item) = data.items.iter_mut().find(|i| i.id == item_id) {
        item.pending_action = Some(action);
        save_data(&data);
    }
}

/// Change a waiting action's parameters before it runs (the user edited a
/// drafted reply). The body is rebuilt so the inbox shows what will go out.
/// `None` when the item is gone or its action already ran.
pub fn update_pending(item_id: &str, f: impl FnOnce(&mut serde_json::Value)) -> Option<InboxItem> {
    let _guard = write_lock();
    let mut data = load_data();
    let item = data.items.iter_mut().find(|i| i.id == item_id)?;
    let action = item.pending_action.as_mut()?;
    f(&mut action.params);
    let described = crate::connectors::composio::describe_action(&action.tool, &action.params);
    item.body = described.lines().skip(1).collect::<Vec<_>>().join("\n");
    let updated = item.clone();
    save_data(&data);
    Some(updated)
}

/// The waiting action ran: the item becomes an ordinary, read record of it.
pub fn mark_action_done(item_id: &str) {
    let _guard = write_lock();
    let mut data = load_data();
    if let Some(item) = data.items.iter_mut().find(|i| i.id == item_id) {
        item.kind = "summary".to_string();
        item.title = format!("Done: {}", item.title);
        item.read = true;
        item.done_at = Some(now_ms());
        save_data(&data);
    }
}

/// Move items to Done (read as well) or back to the Inbox. Returns how many changed.
pub fn set_done(ids: &[String], done: bool) -> usize {
    let _guard = write_lock();
    let mut data = load_data();
    let now = now_ms();
    let mut changed = 0;
    for i in data.items.iter_mut().filter(|i| ids.contains(&i.id)) {
        if i.done_at.is_some() != done {
            i.done_at = done.then_some(now);
            changed += 1;
        }
        if done {
            i.read = true;
        }
    }
    if changed > 0 {
        save_data(&data);
    }
    changed
}

pub fn mark_read(item_id: &str) -> bool {
    let _guard = write_lock();
    let mut data = load_data();
    let item = data.items.iter_mut().find(|i| i.id == item_id);
    if let Some(i) = item {
        i.read = true;
        save_data(&data);
        true
    } else {
        false
    }
}

pub fn mark_all_read() -> usize {
    let _guard = write_lock();
    let mut data = load_data();
    let mut changed = 0;
    for i in data.items.iter_mut() {
        if !i.read {
            i.read = true;
            changed += 1;
        }
    }
    if changed > 0 {
        save_data(&data);
    }
    changed
}

pub fn delete(item_id: &str) -> bool {
    let _guard = write_lock();
    let mut data = load_data();
    let before = data.items.len();
    data.items.retain(|i| i.id != item_id);
    if data.items.len() != before {
        save_data(&data);
        true
    } else {
        false
    }
}

/// Delete these items in one save (clearing the inbox, or a run of repeats).
/// Only the ids the user saw go, so a message that just arrived stays.
pub fn delete_many(ids: &[String]) -> usize {
    let _guard = write_lock();
    let mut data = load_data();
    let before = data.items.len();
    data.items.retain(|i| !ids.contains(&i.id));
    let removed = before - data.items.len();
    if removed > 0 {
        save_data(&data);
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_action_runs_once_and_queues_once() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev_home = std::env::var_os("ZWORK_HOME");
        let home = std::env::temp_dir().join(format!("zwork-inbox-test-{}", uuid::Uuid::new_v4()));
        std::env::set_var("ZWORK_HOME", &home);

        let unique = uuid::Uuid::new_v4().to_string();
        let action = PendingAction { tool: "composio__GMAIL_SEND_EMAIL".into(), params: serde_json::json!({ "to": unique }) };
        let params = || CreateParams {
            title: "Gmail: send email".into(),
            kind: Some("approval".into()),
            pending_action: Some(action.clone()),
            ..Default::default()
        };
        let item = create(params());
        assert_eq!(create(params()).id, item.id, "a retry must not queue a second send");

        let taken = take_pending(&item.id).expect("first approve claims it");
        assert!(take_pending(&item.id).is_none(), "a double click must not send twice");

        restore_pending(&item.id, taken);
        assert!(take_pending(&item.id).is_some(), "a failed send can be retried");
        mark_action_done(&item.id);
        let done = get_all(false).into_iter().find(|i| i.id == item.id).unwrap();
        assert_eq!((done.kind.as_str(), done.read), ("summary", true));
        assert!(done.done_at.is_some(), "an approved step moves to Done");

        // Once handled (approved or turned down), the same send asked for again
        // gets its own card instead of hiding behind one in Done.
        let again = create(params());
        assert_ne!(again.id, item.id, "an approved step doesn't swallow a new ask");
        assert_eq!(set_done(&[again.id.clone()], true), 1);
        assert_ne!(create(params()).id, again.id, "nor does a declined one");

        // Done and back: read stays, done clears, repeating is a no-op.
        let note = create(CreateParams { title: "Weekly summary".into(), ..Default::default() });
        let ids = vec![note.id.clone()];
        assert_eq!(set_done(&ids, true), 1);
        assert_eq!(set_done(&ids, true), 0, "a second click changes nothing");
        let n = get_all(false).into_iter().find(|i| i.id == note.id).unwrap();
        assert!(n.read && n.done_at.is_some());
        assert_eq!(set_done(&ids, false), 1);
        let n = get_all(false).into_iter().find(|i| i.id == note.id).unwrap();
        assert!(n.read && n.done_at.is_none());

        let _ = std::fs::remove_dir_all(&home);
        match prev_home {
            Some(p) => std::env::set_var("ZWORK_HOME", p),
            None => std::env::remove_var("ZWORK_HOME"),
        }
    }
}
