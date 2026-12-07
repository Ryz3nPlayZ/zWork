use std::fs;
use std::path::PathBuf;

use crate::paths::{memories_dir, memory_md_path, user_md_path, memory_path, task_memory_path};

/// The one switch for zWork's own memory (USER.md, MEMORY.md, project notes and the
/// Settings page for them). Off until an open-source memory replaces it, because it
/// was only half built. Files on disk are left alone, and scheduled jobs still keep
/// their own notes.
pub const ENABLED: bool = false;

const ENTRY_DELIMITER: &str = "\n§\n";
const MEMORY_CHAR_LIMIT: usize = 2200;
const USER_CHAR_LIMIT: usize = 1375;
/// Per-task memory files get a smaller budget — they hold task-specific
/// findings, not a full user profile.
const TASK_CHAR_LIMIT: usize = 1500;

/// Which memory file to target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryTarget {
    /// General agent observations and facts about the environment / projects.
    Memory,
    /// What the agent knows about the user (preferences, style, goals).
    User,
}

impl MemoryTarget {
    pub fn path(&self) -> PathBuf {
        match self {
            MemoryTarget::Memory => memory_md_path(),
            MemoryTarget::User => user_md_path(),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            MemoryTarget::Memory => "MEMORY.md",
            MemoryTarget::User => "USER.md",
        }
    }

    pub fn char_limit(&self) -> usize {
        match self {
            MemoryTarget::Memory => MEMORY_CHAR_LIMIT,
            MemoryTarget::User => USER_CHAR_LIMIT,
        }
    }
}

impl std::str::FromStr for MemoryTarget {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "memory" => Ok(MemoryTarget::Memory),
            "user" => Ok(MemoryTarget::User),
            _ => Err(format!("unknown memory target: {}", s)),
        }
    }
}

/// Read entries from a memory file. Returns an empty vec if the file is missing.
fn read_entries(path: &PathBuf) -> Vec<String> {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    content
        .split(ENTRY_DELIMITER)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Load the curated memory snapshot for injection into the system prompt.
///
/// This mirrors the Hermes / Karpathy-style markdown memory system:
///   - `~/.zwork/memories/USER.md`  — facts about the user
///   - `~/.zwork/memories/MEMORY.md` — general agent observations
/// Entries are separated by `§` (section sign) on its own line.
pub fn load_snapshot() -> (String, String) {
    if !ENABLED {
        return (String::new(), String::new());
    }
    let _ = memories_dir();

    let user_entries = read_entries(&user_md_path());
    let mut memory_entries = read_entries(&memory_md_path());

    // Backward compatibility: if the new MEMORY.md is empty but the legacy
    // ~/.zwork/memory.md exists, treat its non-empty lines as entries.
    if memory_entries.is_empty() {
        if let Ok(legacy) = fs::read_to_string(memory_path()) {
            let legacy_entries: Vec<String> = legacy
                .lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.starts_with('#'))
                .collect();
            if !legacy_entries.is_empty() {
                memory_entries = legacy_entries;
            }
        }
    }

    let user_block = if user_entries.is_empty() {
        "No user profile recorded yet.".to_string()
    } else {
        format!(
            "Profile of the user (from USER.md):\n\n- {}",
            user_entries.join("\n- ")
        )
    };

    let memory_block = if memory_entries.is_empty() {
        "No general memories recorded yet.".to_string()
    } else {
        format!(
            "General observations and facts (from MEMORY.md):\n\n- {}",
            memory_entries.join("\n- ")
        )
    };

    (user_block, memory_block)
}

/// Append a new entry to the target memory file.
pub fn append(target: MemoryTarget, content: &str) -> Result<String, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("Memory content is empty.".to_string());
    }

    let path = target.path();
    let _ = memories_dir();

    let mut entries = read_entries(&path);

    // Deduplicate: don't append an exact duplicate.
    if entries.iter().any(|e| e == content) {
        return Ok(format!("Already recorded in {}.", target.label()));
    }

    // Enforce a rough character budget to keep the system prompt bounded.
    let current_chars: usize = entries.iter().map(|e| e.len()).sum::<usize>()
        + if entries.is_empty() { 0 } else { entries.len() * ENTRY_DELIMITER.len() };
    if current_chars + content.len() > target.char_limit() {
        return Err(format!(
            "{} is near its size limit ({} chars). Remove older entries before adding new ones.",
            target.label(),
            target.char_limit()
        ));
    }

    entries.push(content.to_string());
    let serialized = entries.join(ENTRY_DELIMITER);

    match fs::write(&path, serialized) {
        Ok(_) => Ok(format!("Saved to {}.", target.label())),
        Err(e) => Err(format!("Failed to write {}: {}", target.label(), e)),
    }
}

// ─── Per-task memory ──────────────────────────────────────────────────────────
//
// Scheduled tasks keep their own memory file (`~/.zwork/memories/task_<id>.md`)
// so that, e.g., the invoice-monitor task doesn't pollute the calendar task's
// notes. The append/dedup/budget logic mirrors the global files but is keyed by
// task id. Only valid inside a scheduled-task run — interactive chats cannot
// write to a task file (there's no task context to key on).

/// Append a new entry to a scheduled task's memory file.
pub fn append_task(task_id: &str, content: &str) -> Result<String, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("Memory content is empty.".to_string());
    }

    let path = task_memory_path(task_id);
    let _ = memories_dir();

    let mut entries = read_entries(&path);

    if entries.iter().any(|e| e == content) {
        return Ok("Already recorded for this task.".to_string());
    }

    let current_chars: usize = entries.iter().map(|e| e.len()).sum::<usize>()
        + if entries.is_empty() { 0 } else { entries.len() * ENTRY_DELIMITER.len() };
    if current_chars + content.len() > TASK_CHAR_LIMIT {
        return Err(format!(
            "This task's memory is near its size limit ({} chars). Remove older entries before adding new ones.",
            TASK_CHAR_LIMIT
        ));
    }

    entries.push(content.to_string());
    let serialized = entries.join(ENTRY_DELIMITER);

    match fs::write(&path, serialized) {
        Ok(_) => Ok("Saved to task memory.".to_string()),
        Err(e) => Err(format!("Failed to write task memory: {}", e)),
    }
}

/// Bytes the entries take once joined, as counted against `char_limit`.
fn size(entries: &[String]) -> usize {
    entries.iter().map(|e| e.len()).sum::<usize>() + entries.len().saturating_sub(1) * ENTRY_DELIMITER.len()
}

/// Index of the one entry containing `substring`. Several matches is an error
/// so a short substring can't change or delete the wrong fact.
fn find_one(entries: &[String], label: &str, substring: &str) -> Result<usize, String> {
    let substring = substring.trim();
    if substring.is_empty() {
        return Err("Say which saved entry to change: pass a short piece of it as old_text.".to_string());
    }
    let hits: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.contains(substring))
        .map(|(i, _)| i)
        .collect();
    match hits[..] {
        [i] => Ok(i),
        [] => Err(format!("No entry in {} contains '{}'.", label, substring)),
        _ => Err(format!(
            "{} entries in {} contain '{}'. Use a longer piece of the one you mean.",
            hits.len(),
            label,
            substring
        )),
    }
}

/// Replace the one entry that contains `substring` with `content`.
pub fn replace(target: MemoryTarget, substring: &str, content: &str) -> Result<String, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("Replacement content is empty.".to_string());
    }

    let path = target.path();
    let mut entries = read_entries(&path);
    let i = find_one(&entries, target.label(), substring)?;
    entries[i] = content.to_string();
    if size(&entries) > target.char_limit() {
        return Err(format!(
            "That would put {} over its size limit ({} chars). Shorten it or remove an older entry first.",
            target.label(),
            target.char_limit()
        ));
    }

    let serialized = entries.join(ENTRY_DELIMITER);
    match fs::write(&path, serialized) {
        Ok(_) => Ok(format!("Updated {}.", target.label())),
        Err(e) => Err(format!("Failed to write {}: {}", target.label(), e)),
    }
}

/// Remove the one entry that contains `substring`.
pub fn remove(target: MemoryTarget, substring: &str) -> Result<String, String> {
    let path = target.path();
    let mut entries = read_entries(&path);
    let i = find_one(&entries, target.label(), substring)?;
    entries.remove(i);

    let serialized = entries.join(ENTRY_DELIMITER);
    match fs::write(&path, serialized) {
        Ok(_) => Ok(format!("Removed from {}.", target.label())),
        Err(e) => Err(format!("Failed to write {}: {}", target.label(), e)),
    }
}

/// Replace the one entry that contains `substring` in a scheduled task's memory file.
pub fn replace_task(task_id: &str, substring: &str, content: &str) -> Result<String, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("Replacement content is empty.".to_string());
    }

    let path = task_memory_path(task_id);
    let mut entries = read_entries(&path);
    let i = find_one(&entries, "this task's memory", substring)?;
    entries[i] = content.to_string();
    if size(&entries) > TASK_CHAR_LIMIT {
        return Err(format!(
            "That would put this task's memory over its size limit ({} chars). Shorten it or remove an older entry first.",
            TASK_CHAR_LIMIT
        ));
    }

    let serialized = entries.join(ENTRY_DELIMITER);
    match fs::write(&path, serialized) {
        Ok(_) => Ok("Updated task memory.".to_string()),
        Err(e) => Err(format!("Failed to write task memory: {}", e)),
    }
}

/// Remove the one entry that contains `substring` from a scheduled task's memory file.
pub fn remove_task(task_id: &str, substring: &str) -> Result<String, String> {
    let path = task_memory_path(task_id);
    let mut entries = read_entries(&path);
    let i = find_one(&entries, "this task's memory", substring)?;
    entries.remove(i);

    let serialized = entries.join(ENTRY_DELIMITER);
    match fs::write(&path, serialized) {
        Ok(_) => Ok("Removed from task memory.".to_string()),
        Err(e) => Err(format!("Failed to write task memory: {}", e)),
    }
}

/// Read all entries from the target memory file.
#[allow(dead_code)]
pub fn read(target: MemoryTarget) -> String {
    let entries = read_entries(&target.path());
    if entries.is_empty() {
        return format!("{} is empty.", target.label());
    }
    format!("{} entries:\n\n- {}", target.label(), entries.join("\n- "))
}

/// Build a concise time-awareness block for the system prompt.
///
/// Includes: now, today, yesterday, the start/end of the current week, and a
/// 7-day look-ahead. This is enough for the agent to make sensible references
/// to "yesterday", "this week", "next week", etc.
pub fn build_timeline_block() -> String {
    use chrono::{Datelike, Local, NaiveDate};

    let now = Local::now();
    let today = now.date_naive();
    let yesterday = today.pred_opt().unwrap_or(today);
    let tomorrow = today.succ_opt().unwrap_or(today);

    let weekday = today.weekday();
    let days_since_monday = weekday.num_days_from_monday() as i64;
    let monday = today - chrono::Duration::days(days_since_monday);
    let sunday = monday + chrono::Duration::days(6);
    let next_monday = sunday + chrono::Duration::days(1);
    let next_sunday = next_monday + chrono::Duration::days(6);

    let date_fmt = |d: NaiveDate| d.format("%A, %B %e, %Y").to_string();

    // Day-level only: the exact time rides in each turn's <turn-context>, so this
    // block (and the cached system prompt) stays the same all day.
    format!(
        "Today: {today_str} (time zone {tz})\n\
        Yesterday: {yesterday_str}\n\
        Tomorrow: {tomorrow_str}\n\
        This week: {week_start} – {week_end}\n\
        Next week: {next_week_start} – {next_week_end}",
        tz = now.format("%Z").to_string(),
        today_str = date_fmt(today),
        yesterday_str = date_fmt(yesterday),
        tomorrow_str = date_fmt(tomorrow),
        week_start = date_fmt(monday),
        week_end = date_fmt(sunday),
        next_week_start = date_fmt(next_monday),
        next_week_end = date_fmt(next_sunday),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Env-mutating test: holds HOME_ENV_LOCK and cleans up after itself.
    #[test]
    fn replace_and_remove_touch_exactly_one_entry() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-memory-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let t = MemoryTarget::Memory;
        append(t, "Invoices go out on the 1st").unwrap();
        append(t, "Invoices are sent from billing@ address").unwrap();
        append(t, "Report deadline is Friday").unwrap();

        // Ambiguous match changes nothing.
        assert!(replace(t, "Invoices", "x").unwrap_err().contains("2 entries"));
        assert!(remove(t, "Invoices").is_err());
        assert!(remove(t, "nothing like this").is_err());

        replace(t, "deadline", "Report deadline moved to Monday").unwrap();
        remove(t, "on the 1st").unwrap();
        assert_eq!(
            read_entries(&t.path()),
            vec!["Invoices are sent from billing@ address", "Report deadline moved to Monday"]
        );
        assert!(replace(t, "Monday", &"y".repeat(t.char_limit())).unwrap_err().contains("size limit"));

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Env-mutating test: holds HOME_ENV_LOCK and cleans up after itself.
    #[test]
    fn task_notes_can_be_replaced_and_removed() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-memory-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        append_task("task-1", "The vendor sent the invoice on the 3rd").unwrap();
        append_task("task-1", "The invoice totals live in Reports/monthly.xlsx").unwrap();

        // Ambiguous match changes nothing.
        assert!(replace_task("task-1", "invoice", "x").unwrap_err().contains("entries"));
        assert!(remove_task("task-1", "invoice").is_err());

        replace_task("task-1", "on the 3rd", "The vendor sent the invoice on the 5th").unwrap();
        remove_task("task-1", "monthly.xlsx").unwrap();
        assert_eq!(
            read_entries(&task_memory_path("task-1")),
            vec!["The vendor sent the invoice on the 5th"]
        );

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}
