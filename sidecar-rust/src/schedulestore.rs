use serde::{Deserialize, Serialize};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::paths::schedules_path;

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

/// A user-configured recurring task. The scheduler loop fires it on its
/// schedule and posts findings to the inbox.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ScheduledTask {
    pub id: String,
    pub title: String,
    /// The objective sent to the agent as the user message on each run.
    pub prompt: String,
    /// `"time"` (interval or daily) or `"email"` (runs when matching mail
    /// arrives in the on-device Gmail cache; see `email_triggers`).
    #[serde(default = "default_trigger_time")]
    pub trigger_type: String,
    /// Email trigger: an address (`ana@acme.com`) or a domain (`acme.com`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_from: Option<String>,
    /// Email trigger: words the subject must contain (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_subject_contains: Option<String>,
    /// Email trigger: mail received before this (epoch-ms) never fires it, so
    /// what was already in the mailbox when the trigger was set is left alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_since: Option<u64>,
    /// Email trigger: message ids that already started a run (fire at most once).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub email_seen: Vec<String>,
    /// Email trigger: start times of runs in the last hour (the flood cap).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub email_runs: Vec<u64>,
    /// Every N minutes. Mutually exclusive with `daily_time`.
    #[serde(default)]
    pub interval_minutes: Option<u32>,
    /// `"HH:MM"` (24h, local time). Mutually exclusive with `interval_minutes`.
    #[serde(default)]
    pub daily_time: Option<String>,
    /// Weekdays the daily task runs. 0=Sun..6=Sat. `None`/empty = every day.
    #[serde(default)]
    pub daily_weekdays: Option<Vec<u32>>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Where run findings get delivered. v1 = `"inbox"` (default).
    #[serde(default = "default_inbox_channel")]
    pub notify_channel: String,
    /// Override model; `None` = use the default model from settings.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub crew_id: String,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub last_run_at: Option<u64>,
    #[serde(default)]
    pub next_run_at: Option<u64>,
    /// The most recent run's automation chat id.
    #[serde(default)]
    pub last_chat_id: Option<String>,
    /// Post to the inbox only when the result differs from `last_result`
    /// (a "watch": tell me when the price drops, when the page changes).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_when_changed: bool,
    /// What the latest posted run found, for the next run to compare with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_result: Option<String>,
    /// App actions the user lets this job do on its own (see `standing`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<crate::standing::StandingYes>,
}

fn default_trigger_time() -> String { "time".to_string() }
fn default_true() -> bool { true }
fn default_inbox_channel() -> String { "inbox".to_string() }

#[derive(Serialize, Deserialize, Default)]
struct ScheduleStoreData {
    #[serde(default)]
    tasks: Vec<ScheduledTask>,
}

// ─── Persistence ──────────────────────────────────────────────────────────────

fn load_data() -> ScheduleStoreData {
    let p = schedules_path();
    if !p.exists() {
        return ScheduleStoreData::default();
    }
    let content = match fs::read_to_string(&p) {
        Ok(c) => c,
        Err(_) => return ScheduleStoreData::default(),
    };
    serde_json::from_str(&content).unwrap_or_default()
}

fn save_data(data: &ScheduleStoreData) {
    let p = schedules_path();
    if let Ok(content) = serde_json::to_string_pretty(data) {
        if let Err(e) = crate::paths::replace_file(&p, content.as_bytes()) {
            tracing::warn!("could not save {}: {e}", p.display());
        }
    }
}

/// Held across every load-modify-save (each `let mut data`), so two writers
/// (the scheduler, a chat tool, the app) can't both load, change and save and
/// lose one of the changes.
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

// ─── CRUD ─────────────────────────────────────────────────────────────────────

pub fn get_all() -> Vec<ScheduledTask> {
    load_data().tasks
}

pub fn get(task_id: &str) -> Option<ScheduledTask> {
    load_data().tasks.into_iter().find(|t| t.id == task_id)
}

/// Count of currently enabled tasks. Used for free-tier task-cap enforcement.
pub fn count_enabled() -> usize {
    load_data().tasks.iter().filter(|t| t.enabled).count()
}

#[derive(Default)]
pub struct CreateParams {
    pub title: String,
    pub prompt: String,
    pub trigger_type: Option<String>,
    pub interval_minutes: Option<u32>,
    pub daily_time: Option<String>,
    pub daily_weekdays: Option<Vec<u32>>,
    pub enabled: Option<bool>,
    pub notify_channel: Option<String>,
    pub model: Option<String>,
    pub crew_id: Option<String>,
    pub email_from: Option<String>,
    pub email_subject_contains: Option<String>,
    pub only_when_changed: Option<bool>,
}

pub fn create(p: CreateParams) -> ScheduledTask {
    let _write = write_lock();
    let mut data = load_data();
    let now = now_ms();
    let mut task = ScheduledTask {
        id: uid(),
        title: p.title,
        prompt: p.prompt,
        trigger_type: p.trigger_type.unwrap_or_else(default_trigger_time),
        interval_minutes: p.interval_minutes,
        daily_time: p.daily_time,
        daily_weekdays: p.daily_weekdays,
        enabled: p.enabled.unwrap_or(true),
        notify_channel: p.notify_channel.unwrap_or_else(default_inbox_channel),
        model: p.model,
        crew_id: p.crew_id.unwrap_or_default(),
        created_at: now,
        updated_at: now,
        last_run_at: None,
        next_run_at: None,
        last_chat_id: None,
        only_when_changed: p.only_when_changed.unwrap_or(false),
        ..Default::default()
    };
    if task.trigger_type == "email" {
        task.email_from = clean(p.email_from);
        task.email_subject_contains = clean(p.email_subject_contains);
        task.email_since = Some(now);
    }
    // Without a next run the scheduler never picks the task up.
    if task.enabled {
        task.next_run_at = crate::scheduler::compute_next_run(&task, now);
    }
    data.tasks.push(task.clone());
    save_data(&data);
    task
}

#[derive(Default)]
pub struct UpdateParams {
    pub title: Option<String>,
    pub prompt: Option<String>,
    pub trigger_type: Option<String>,
    pub interval_minutes: Option<Option<u32>>,
    pub daily_time: Option<Option<String>>,
    pub daily_weekdays: Option<Option<Vec<u32>>>,
    pub enabled: Option<bool>,
    pub notify_channel: Option<String>,
    pub model: Option<Option<String>>,
    pub crew_id: Option<String>,
    pub email_from: Option<Option<String>>,
    pub email_subject_contains: Option<Option<String>>,
    pub only_when_changed: Option<bool>,
}

/// Update a scheduled task. The `Option<Option<T>>` fields let callers
/// distinguish "leave unchanged" (`None`) from "clear this field"
/// (`Some(None)`), which matters for switching between interval and daily.
/// Errors if the task is missing or the edit leaves it without a valid trigger.
pub fn update(task_id: &str, p: UpdateParams) -> Result<ScheduledTask, String> {
    let _write = write_lock();
    let mut data = load_data();
    let task = data.tasks.iter_mut().find(|t| t.id == task_id).ok_or("Scheduled task not found")?;
    let before = task.clone();
    if let Some(t) = p.title { task.title = t; }
    if let Some(pr) = p.prompt {
        // A new objective makes the old result meaningless to compare with.
        if pr != task.prompt { task.last_result = None; }
        task.prompt = pr;
    }
    if let Some(tt) = p.trigger_type { task.trigger_type = tt; }
    if let Some(im) = p.interval_minutes { task.interval_minutes = im; }
    if let Some(dt) = p.daily_time { task.daily_time = dt; }
    if let Some(dw) = p.daily_weekdays { task.daily_weekdays = dw; }
    if let Some(e) = p.enabled { task.enabled = e; }
    if let Some(nc) = p.notify_channel { task.notify_channel = nc; }
    if let Some(m) = p.model { task.model = m; }
    if let Some(id) = p.crew_id { task.crew_id = id; }
    if let Some(f) = p.email_from { task.email_from = clean(f); }
    if let Some(s) = p.email_subject_contains { task.email_subject_contains = clean(s); }
    if let Some(w) = p.only_when_changed {
        // Switching it off and on again starts the comparison afresh.
        if w != task.only_when_changed { task.last_result = None; }
        task.only_when_changed = w;
    }
    let now = now_ms();
    if task.trigger_type == "email" {
        // An email job has no clock.
        task.interval_minutes = None;
        task.daily_time = None;
        task.daily_weekdays = None;
        if before.trigger_type != "email" {
            check_email_trigger_allowed()?;
        }
        check_email_filter(&task.email_from, &task.email_subject_contains)?;
        // A new or changed filter starts from now: mail already there never fires it.
        if before.trigger_type != "email"
            || before.email_from != task.email_from
            || before.email_subject_contains != task.email_subject_contains
        {
            task.email_since = Some(now);
            task.email_seen.clear();
        }
    } else if task.trigger_type == "time" {
        if task.interval_minutes.is_none() && task.daily_time.is_none() {
            return Err("A schedule is required: set interval_minutes or daily_time".into());
        }
    } else {
        return Err(format!("Unknown trigger_type '{}': use \"time\" or \"email\"", task.trigger_type));
    }
    // A new time or switching the task on starts the clock from now; a paused
    // task has no next run. Renaming or rewording leaves the next run alone.
    if timing_changed(&before, task) || before.enabled != task.enabled {
        task.next_run_at = if task.enabled { crate::scheduler::compute_next_run(task, now) } else { None };
    }
    task.updated_at = now;
    let result = task.clone();
    save_data(&data);
    Ok(result)
}

/// Trimmed, with empty meaning unset.
fn clean(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Jobs that run when an email arrives need Mail, which is hidden for now.
/// Existing ones stay saved and never fire.
pub fn check_email_trigger_allowed() -> Result<(), String> {
    if crate::mail::enabled() {
        Ok(())
    } else {
        Err("Jobs that run when an email arrives aren't available yet. Use a time (every N minutes, or daily).".into())
    }
}

/// An email trigger needs a sender and/or subject words, and nothing that could
/// match every message by accident.
pub fn check_email_filter(from: &Option<String>, subject: &Option<String>) -> Result<(), String> {
    let from = from.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let subject = subject.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if from.is_none() && subject.is_none() {
        return Err("An email trigger needs email_from (an address or domain) and/or email_subject_contains".into());
    }
    if let Some(f) = from {
        let domain = f.rsplit('@').next().unwrap_or("");
        if f.len() > 200 || f.contains(char::is_whitespace) || !domain.contains('.') || f.matches('@').count() > 1 {
            return Err(format!("email_from must be an address like ana@acme.com or a domain like acme.com. Got '{f}'."));
        }
    }
    if subject.is_some_and(|s| s.chars().count() > 200) {
        return Err("email_subject_contains is too long (200 characters at most)".into());
    }
    Ok(())
}

/// Whether an edit changed when the task runs. The app sends every timing
/// field on each save, so compare values rather than presence.
fn timing_changed(before: &ScheduledTask, after: &ScheduledTask) -> bool {
    let days = |t: &ScheduledTask| {
        let mut d = t.daily_weekdays.clone().unwrap_or_default();
        d.sort_unstable();
        d.dedup();
        d
    };
    before.interval_minutes != after.interval_minutes
        || before.daily_time != after.daily_time
        || days(before) != days(after)
}

/// Record the outcome of a run and advance the schedule. Returns the updated task.
pub fn set_run_state(
    task_id: &str,
    last_run_at: u64,
    next_run_at: Option<u64>,
    last_chat_id: &str,
) -> Option<ScheduledTask> {
    let _write = write_lock();
    let mut data = load_data();
    let task = data.tasks.iter_mut().find(|t| t.id == task_id)?;
    task.last_run_at = Some(last_run_at);
    task.next_run_at = next_run_at;
    task.last_chat_id = Some(last_chat_id.to_string());
    task.updated_at = now_ms();
    let result = task.clone();
    save_data(&data);
    Some(result)
}

/// Record that these messages started a run of an email task, as soon as the
/// run has claimed the task, so a crash or restart can't fire them again.
pub fn note_email_run(task_id: &str, message_ids: &[String], now: u64) {
    let _write = write_lock();
    let mut data = load_data();
    if let Some(task) = data.tasks.iter_mut().find(|t| t.id == task_id) {
        task.email_seen.extend(message_ids.iter().cloned());
        // shortcut: keeps the newest 1000 ids, enough for the 24h look-back unless
        // over 1000 matching mails arrive in a day; then store dates with the ids.
        let excess = task.email_seen.len().saturating_sub(1000);
        task.email_seen.drain(..excess);
        task.email_runs.retain(|t| now.saturating_sub(*t) < 3_600_000);
        task.email_runs.push(now);
        save_data(&data);
    }
}

/// Note a run's chat as soon as it starts, so anything the run posts to the
/// inbox can be traced to its task. Saving it only at the end left a task's
/// first run with no task and later runs pointing at the previous one.
pub fn set_last_chat(task_id: &str, chat_id: &str) {
    let _write = write_lock();
    let mut data = load_data();
    if let Some(task) = data.tasks.iter_mut().find(|t| t.id == task_id) {
        task.last_chat_id = Some(chat_id.to_string());
        save_data(&data);
    }
}

/// Longest `last_result` kept, in characters.
pub const LAST_RESULT_MAX_CHARS: usize = 2000;

/// Remember what a watch job's run found, for the next run to compare with.
pub fn set_last_result(task_id: &str, text: &str) {
    let _write = write_lock();
    let mut data = load_data();
    if let Some(task) = data.tasks.iter_mut().find(|t| t.id == task_id) {
        task.last_result = Some(text.trim().chars().take(LAST_RESULT_MAX_CHARS).collect());
        save_data(&data);
    }
}

/// The scheduled task whose current or latest run is this chat.
pub fn task_for_chat(chat_id: &str) -> Option<String> {
    get_all().into_iter().find(|t| t.last_chat_id.as_deref() == Some(chat_id)).map(|t| t.id)
}

/// The user said yes to this action for every coming run of the job.
pub fn allow(task_id: &str, yes: crate::standing::StandingYes) {
    let _write = write_lock();
    let mut data = load_data();
    let Some(task) = data.tasks.iter_mut().find(|t| t.id == task_id) else { return };
    if !task.allowed.iter().any(|a| a.tool == yes.tool && a.fixed == yes.fixed) {
        task.allowed.push(yes);
        save_data(&data);
    }
}

/// The job asks for this again from now on.
pub fn stop_allowing(task_id: &str, rule_id: &str) -> bool {
    let _write = write_lock();
    let mut data = load_data();
    let Some(task) = data.tasks.iter_mut().find(|t| t.id == task_id) else { return false };
    let before = task.allowed.len();
    task.allowed.retain(|a| a.id != rule_id);
    let removed = task.allowed.len() < before;
    if removed {
        save_data(&data);
    }
    removed
}

/// Whether this run's job may do this on its own. Uses up the yes for the run.
pub fn use_allowed(chat_id: &str, run_id: &str, tool: &str, params: &serde_json::Value) -> bool {
    let _write = write_lock();
    let mut data = load_data();
    let Some(task) = data.tasks.iter_mut().find(|t| t.last_chat_id.as_deref() == Some(chat_id)) else { return false };
    let Some(yes) = task.allowed.iter_mut().find(|a| a.last_run.as_deref() != Some(run_id) && a.covers(tool, params)) else { return false };
    yes.last_run = Some(run_id.to_string());
    save_data(&data);
    true
}

pub fn delete(task_id: &str) -> bool {
    let _write = write_lock();
    let mut data = load_data();
    let before = data.tasks.len();
    data.tasks.retain(|t| t.id != task_id);
    if data.tasks.len() != before {
        save_data(&data);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(interval: Option<u32>, time: Option<&str>, days: Option<Vec<u32>>) -> ScheduledTask {
        ScheduledTask {
            id: "t".into(),
            title: "t".into(),
            prompt: "p".into(),
            trigger_type: "time".into(),
            interval_minutes: interval,
            daily_time: time.map(String::from),
            daily_weekdays: days,
            enabled: true,
            notify_channel: "inbox".into(),
            model: None,
            crew_id: String::new(),
            created_at: 0,
            updated_at: 0,
            last_run_at: None,
            next_run_at: None,
            last_chat_id: None,
            ..Default::default()
        }
    }

    #[test]
    fn resending_the_same_timing_is_not_a_change() {
        let a = task(None, Some("09:00"), Some(vec![5, 1, 3]));
        let b = task(None, Some("09:00"), Some(vec![1, 3, 5]));
        assert!(!timing_changed(&a, &b));
        assert!(!timing_changed(&task(Some(60), None, None), &task(Some(60), None, Some(vec![]))));
    }

    #[test]
    fn a_new_time_day_or_interval_is_a_change() {
        let a = task(None, Some("09:00"), Some(vec![1]));
        assert!(timing_changed(&a, &task(None, Some("10:00"), Some(vec![1]))));
        assert!(timing_changed(&a, &task(None, Some("09:00"), Some(vec![1, 2]))));
        assert!(timing_changed(&a, &task(Some(120), None, None)));
    }

    #[test]
    fn schedules_saved_before_email_triggers_still_load() {
        let old = r#"{"tasks":[{"id":"a","title":"Daily","prompt":"p","trigger_type":"time",
            "daily_time":"09:00","enabled":true,"created_at":1,"updated_at":2,"next_run_at":3}]}"#;
        let data: ScheduleStoreData = serde_json::from_str(old).unwrap();
        let t = &data.tasks[0];
        assert_eq!((t.trigger_type.as_str(), t.daily_time.as_deref()), ("time", Some("09:00")));
        assert!(t.email_from.is_none() && t.email_seen.is_empty() && t.email_since.is_none());
        // And a time task doesn't grow empty email fields on save.
        assert!(!serde_json::to_string(t).unwrap().contains("email"));
    }

    #[test]
    fn email_filter_needs_a_sender_or_subject() {
        assert!(check_email_filter(&None, &None).is_err());
        assert!(check_email_filter(&Some("  ".into()), &Some("".into())).is_err());
        assert!(check_email_filter(&Some("ana@acme.com".into()), &None).is_ok());
        assert!(check_email_filter(&Some("acme.com".into()), &None).is_ok());
        assert!(check_email_filter(&Some("@acme.com".into()), &None).is_ok());
        assert!(check_email_filter(&None, &Some("Rent".into())).is_ok());
        assert!(check_email_filter(&Some("my landlord".into()), &None).is_err());
        assert!(check_email_filter(&Some("acme".into()), &None).is_err());
    }
}
