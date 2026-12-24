//! Notes: markdown files in `ZWORK_HOME/notes/`, one per note, that the user
//! browses on the Notes page and the agent reads and adds to.
//!
//! Meeting notes are ordinary notes tied to a calendar event, so the Today
//! page can show a meeting's notes from last time beside it. Each file starts
//! with a front-matter block (JSON, which is also valid YAML) and then the
//! body, so the folder stays readable in any editor.

use axum::{
    extract::{Path, Query},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct MeetingRef {
    /// The calendar event id (or a local event id).
    pub id: String,
    pub title: String,
    /// When it starts, RFC 3339 or a bare date.
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub attendees: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
struct FrontMatter {
    id: String,
    title: String,
    created_at: i64,
    updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    meeting: Option<MeetingRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub meeting: Option<MeetingRef>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteSummary {
    pub id: String,
    pub title: String,
    pub excerpt: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub meeting: Option<MeetingRef>,
}

impl Note {
    pub(crate) fn summary(&self) -> NoteSummary {
        let excerpt = excerpt(&self.body);
        NoteSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            excerpt,
            created_at: self.created_at,
            updated_at: self.updated_at,
            meeting: self.meeting.clone(),
        }
    }
}

/// The list's one-line preview: plain text, list items and lines joined with " · ".
/// Headings and a meeting note's "**Date:**" line are left out (the row already shows the date).
fn excerpt(body: &str) -> String {
    body.lines()
        .map(str::trim)
        // Headings, the Date line, rules ("---", "* * *") and code fences say nothing in a preview.
        .filter(|l| !l.starts_with('#') && !l.starts_with("**Date:**") && !l.starts_with("```") && !l.chars().all(|c| matches!(c, '-' | '*' | '_' | ' ')))
        .map(|l| {
            // Quote and list marks, then a checkbox, then "1. ".
            let l = if l.starts_with("**") { l } else { l.trim_start_matches(['>', '-', '*', '+', ' ']) };
            let l = ["[ ]", "[x]", "[X]"].iter().find_map(|b| l.strip_prefix(b)).map_or(l, str::trim_start);
            match l.split_once(". ") {
                Some((n, rest)) if !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()) => rest,
                _ => l,
            }
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
        .replace("**", "") // bold marks: the list shows plain text
        .chars()
        .take(160)
        .collect()
}

fn write_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn notes_dir() -> PathBuf {
    let d = crate::paths::home_dir().join("notes");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn note_path(id: &str) -> Option<PathBuf> {
    crate::paths::is_safe_id(id).then(|| notes_dir().join(format!("{id}.md")))
}

pub(crate) fn render(note: &Note) -> String {
    let front = FrontMatter {
        id: note.id.clone(),
        title: note.title.clone(),
        created_at: note.created_at,
        updated_at: note.updated_at,
        meeting: note.meeting.clone(),
        tags: note.tags.clone(),
    };
    format!("---\n{}\n---\n\n{}\n", serde_json::to_string(&front).unwrap_or_default(), note.body.trim_end())
}

pub(crate) fn parse(text: &str) -> Option<Note> {
    let rest = text.strip_prefix("---\n")?;
    let end = rest.find("\n---")?;
    let front: FrontMatter = serde_json::from_str(rest[..end].trim()).ok()?;
    let body = rest[end + 4..].trim_start_matches('\n').trim_end().to_string();
    Some(Note {
        id: front.id,
        title: front.title,
        body,
        created_at: front.created_at,
        updated_at: front.updated_at,
        meeting: front.meeting,
        tags: front.tags,
    })
}

fn save(note: &Note) -> Result<(), String> {
    let path = note_path(&note.id).ok_or("bad note id")?;
    crate::paths::replace_file(&path, render(note).as_bytes()).map_err(|e| e.to_string())
}

pub fn all() -> Vec<Note> {
    let Ok(entries) = std::fs::read_dir(notes_dir()) else { return Vec::new() };
    let mut notes: Vec<Note> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|t| parse(&t))
        .collect();
    notes.sort_by_key(|n| std::cmp::Reverse(n.updated_at));
    notes
}

pub fn get(id: &str) -> Option<Note> {
    let text = std::fs::read_to_string(note_path(id)?).ok()?;
    parse(&text)
}

pub fn create(title: &str, body: &str, meeting: Option<MeetingRef>, tags: Vec<String>) -> Result<Note, String> {
    let _guard = write_lock();
    let now = now_ms();
    let title = title.trim();
    let note = Note {
        id: uuid::Uuid::new_v4().simple().to_string(),
        title: if title.is_empty() { "Untitled note".into() } else { title.chars().take(200).collect() },
        body: body.trim().to_string(),
        created_at: now,
        updated_at: now,
        meeting,
        tags,
    };
    save(&note)?;
    Ok(note)
}

pub fn update(id: &str, title: Option<&str>, body: Option<&str>) -> Result<Note, String> {
    let _guard = write_lock();
    let mut note = get(id).ok_or("No such note")?;
    if let Some(t) = title {
        let t = t.trim();
        if !t.is_empty() {
            note.title = t.chars().take(200).collect();
        }
    }
    if let Some(b) = body {
        note.body = b.trim_end().to_string();
    }
    note.updated_at = now_ms();
    save(&note)?;
    Ok(note)
}

/// Add text to the end of a note. The agent only ever appends, so it can't
/// lose what the user wrote.
pub fn append(id: &str, text: &str) -> Result<Note, String> {
    let _guard = write_lock();
    let mut note = get(id).ok_or("No such note")?;
    let text = text.trim();
    if !text.is_empty() {
        note.body = if note.body.is_empty() { text.to_string() } else { format!("{}\n\n{}", note.body, text) };
        note.updated_at = now_ms();
        save(&note)?;
    }
    Ok(note)
}

pub fn delete(id: &str) -> bool {
    let _guard = write_lock();
    note_path(id).is_some_and(|p| std::fs::remove_file(p).is_ok())
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '@' && c != '.')
        .map(|w| w.trim_matches('.').to_string())
        .filter(|w| w.len() > 1)
        .collect()
}

/// Notes containing every word of the query, best title matches first.
pub fn search(query: &str, limit: usize) -> Vec<Note> {
    rank(all(), query, limit)
}

/// `notes` containing every word of the query, best title matches first.
pub(crate) fn rank(notes: Vec<Note>, query: &str, limit: usize) -> Vec<Note> {
    let q = words(query);
    let mut scored: Vec<(usize, Note)> = notes
        .into_iter()
        .filter_map(|n| {
            if q.is_empty() {
                return Some((0, n));
            }
            let title = n.title.to_lowercase();
            let hay = format!("{} {} {}", title, n.body.to_lowercase(), n.tags.join(" ").to_lowercase());
            q.iter().all(|w| hay.contains(w.as_str())).then(|| {
                let in_title = q.iter().filter(|w| title.contains(w.as_str())).count();
                (in_title, n)
            })
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.updated_at.cmp(&a.1.updated_at)));
    scored.into_iter().take(limit).map(|(_, n)| n).collect()
}

/// Normalise a meeting title so "Weekly sync (Nov 12)" matches "Weekly sync".
fn meeting_key(title: &str) -> String {
    let lower = title.to_lowercase();
    let cut = lower.split(['(', '[', '|', '@']).next().unwrap_or("");
    cut.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Notes from earlier meetings like this one: the same event series or
/// title, or most of the same people.
pub fn for_meeting(meeting: &MeetingRef, limit: usize) -> Vec<NoteSummary> {
    let key = meeting_key(&meeting.title);
    let people: std::collections::HashSet<String> = meeting.attendees.iter().map(|a| a.to_lowercase()).collect();
    all()
        .into_iter()
        .filter(|n| {
            let Some(m) = &n.meeting else {
                return !key.is_empty() && meeting_key(&n.title).contains(&key);
            };
            if m.id == meeting.id && m.start == meeting.start {
                return false; // this meeting's own note is shown separately
            }
            let same_title = !key.is_empty() && meeting_key(&m.title) == key;
            let shared = m.attendees.iter().filter(|a| people.contains(&a.to_lowercase())).count();
            same_title || (shared >= 2 || (shared >= 1 && people.len() <= 2))
        })
        .take(limit)
        .map(|n| n.summary())
        .collect()
}

/// The note for this exact meeting, if one was started.
pub fn note_for_meeting(meeting_id: &str, start: &str) -> Option<Note> {
    all().into_iter().find(|n| n.meeting.as_ref().is_some_and(|m| m.id == meeting_id && m.start == start))
}

// ─── Agent ───────────────────────────────────────────────────────────────────

pub fn prompt_block() -> String {
    let notes = all();
    if notes.is_empty() {
        return "\n\n## Notes\nThe user can keep notes in zWork. Use `save_note` when they ask you to note something down or to save meeting notes; nothing is saved yet.".to_string();
    }
    let recent: Vec<String> = notes
        .iter()
        .take(8)
        .map(|n| {
            let day = chrono::DateTime::from_timestamp_millis(n.updated_at)
                .map(|d| d.with_timezone(&chrono::Local).format("%b %e").to_string())
                .unwrap_or_default();
            format!("- {} ({day})", n.title)
        })
        .collect();
    format!(
        "\n\n## Notes\nThe user keeps notes in zWork ({} notes, meeting notes among them). These are part of what you know about their work: \
         when a question touches a meeting, a person or a project, check `search_notes` before answering, and open one with `read_note`. \
         Save with `save_note` only when they ask; it adds a note or appends to one and never overwrites. Most recent:\n{}",
        notes.len(),
        recent.join("\n")
    )
}

pub fn tool_schemas() -> Vec<Value> {
    vec![
        json!({
            "name": "search_notes",
            "description": "Search the user's notes.\nMeeting notes included. Returns id, title, date and an excerpt. Empty query lists the newest.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Words to find in titles and bodies" },
                    "limit": { "type": "integer", "description": "Max notes (default 10)" }
                }
            }
        }),
        json!({
            "name": "read_note",
            "description": "Read one note in full.\nBy its id from search_notes.",
            "parameters": {
                "type": "object",
                "properties": { "note_id": { "type": "string" } },
                "required": ["note_id"]
            }
        }),
        json!({
            "name": "save_note",
            "description": "Save or append to a note.\nOnly one the user asked for. With note_id, the text is appended to that note; without, a new note is made. Never overwrites.",
            "parameters": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Title for a new note" },
                    "body": { "type": "string", "description": "Markdown text" },
                    "note_id": { "type": "string", "description": "Append to this note instead of making a new one" }
                },
                "required": ["body"]
            }
        }),
    ]
}

fn day_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format("%a %b %e %Y").to_string())
        .unwrap_or_default()
}

pub fn run_tool(name: &str, params: &Value) -> Result<String, String> {
    let arg = |k: &str| params.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    match name {
        "search_notes" => {
            let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(10).clamp(1, 30) as usize;
            let found = search(&arg("query"), limit);
            if found.is_empty() {
                return Ok("No notes match.".into());
            }
            Ok(found
                .iter()
                .map(|n| {
                    let s = n.summary();
                    format!("- {} | {} | {} | {}", n.id, n.title, day_of(n.updated_at), s.excerpt)
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "read_note" => {
            let note = get(&arg("note_id")).ok_or("No note with that id. Use search_notes to find it.")?;
            let meeting = note
                .meeting
                .as_ref()
                .map(|m| format!("\nMeeting: {} ({}) with {}", m.title, m.start, m.attendees.join(", ")))
                .unwrap_or_default();
            Ok(format!("# {}\nUpdated {}{meeting}\n\n{}", note.title, day_of(note.updated_at), note.body))
        }
        "save_note" => {
            let body = arg("body");
            if body.is_empty() {
                return Err("body is required".into());
            }
            let id = arg("note_id");
            if id.is_empty() {
                let n = create(&arg("title"), &body, None, Vec::new())?;
                Ok(format!("Saved a new note \"{}\" (id {}).", n.title, n.id))
            } else {
                let n = append(&id, &body)?;
                Ok(format!("Added to \"{}\".", n.title))
            }
        }
        _ => Err(format!("unknown notes tool {name}")),
    }
}

// ─── HTTP ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    q: Option<String>,
}

pub async fn list_handler(Query(q): Query<ListQuery>) -> impl IntoResponse {
    let notes: Vec<NoteSummary> = match q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(query) => search(query, 200).iter().map(Note::summary).collect(),
        None => all().iter().map(Note::summary).collect(),
    };
    Json(json!({ "notes": notes }))
}

#[derive(Deserialize)]
pub struct CreateBody {
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    meeting: Option<MeetingRef>,
}

pub async fn create_handler(Json(b): Json<CreateBody>) -> impl IntoResponse {
    // One note per meeting: opening notes for a meeting twice reopens the first.
    if let Some(m) = &b.meeting {
        if let Some(existing) = note_for_meeting(&m.id, &m.start) {
            return Json(json!({ "ok": true, "note": existing }));
        }
    }
    match create(&b.title, &b.body, b.meeting, Vec::new()) {
        Ok(note) => Json(json!({ "ok": true, "note": note })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn get_handler(Path(id): Path<String>) -> impl IntoResponse {
    match get(&id) {
        Some(note) => Json(json!({ "ok": true, "note": note })),
        None => Json(json!({ "ok": false, "error": "No such note" })),
    }
}

#[derive(Deserialize)]
pub struct UpdateBody {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
}

pub async fn update_handler(Path(id): Path<String>, Json(b): Json<UpdateBody>) -> impl IntoResponse {
    match update(&id, b.title.as_deref(), b.body.as_deref()) {
        Ok(note) => Json(json!({ "ok": true, "note": note })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn delete_handler(Path(id): Path<String>) -> impl IntoResponse {
    Json(json!({ "ok": delete(&id) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_are_plain_lines_joined_with_dots() {
        assert_eq!(excerpt("# Packing\n- Badges\n- **Adapters**\n"), "Badges · Adapters");
        assert_eq!(excerpt("**Date:** Wednesday, December 23 · 2 minutes\n\nWe agreed on Friday."), "We agreed on Friday.");
        assert_eq!(excerpt("1. Book the room\n2. Send invites\n- [ ] Pay\n10.5 is a number"), "Book the room · Send invites · Pay · 10.5 is a number");
        assert_eq!(excerpt(&"é".repeat(500)).chars().count(), 160);
        assert_eq!(excerpt("**Date:** x\n"), "");
        assert_eq!(excerpt("> Quote\n+ plus\n* [X] done\n- [ ]\n-\n---\n* * *\n```rust\nlet a = 1;\n```"), "Quote · plus · done · let a = 1;");
    }

    #[test]
    fn notes_round_trip_search_and_meetings() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("ZWORK_HOME");
        let home = std::env::temp_dir().join(format!("zwork-notes-{}", uuid::Uuid::new_v4()));
        std::env::set_var("ZWORK_HOME", &home);

        let weekly = |start: &str| MeetingRef {
            id: "evt-weekly".into(),
            title: "Weekly sync".into(),
            start: start.into(),
            attendees: vec!["ana@acme.com".into(), "bo@acme.com".into()],
        };
        let last = create("Weekly sync, Nov 20", "Ana owns the pricing page.\nBo: ship by Friday.", Some(weekly("2026-11-20T10:00:00Z")), vec![]).unwrap();
        let mine = create("Groceries", "eggs, milk", None, vec![]).unwrap();

        // The file is plain markdown with front matter and survives a reload.
        let text = std::fs::read_to_string(notes_dir().join(format!("{}.md", last.id))).unwrap();
        assert!(text.starts_with("---\n{") && text.contains("Ana owns the pricing page."));
        assert_eq!(get(&last.id).unwrap(), last);

        assert_eq!(search("pricing", 10).iter().map(|n| n.id.clone()).collect::<Vec<_>>(), vec![last.id.clone()]);
        assert_eq!(search("", 10).len(), 2);

        // Next week's meeting finds last week's notes, not its own or unrelated ones.
        let related = for_meeting(&weekly("2026-11-27T10:00:00Z"), 5);
        assert_eq!(related.iter().map(|n| n.id.clone()).collect::<Vec<_>>(), vec![last.id.clone()]);
        assert!(for_meeting(&weekly("2026-11-20T10:00:00Z"), 5).is_empty());

        // The agent appends and never overwrites.
        run_tool("save_note", &json!({ "note_id": last.id, "body": "Follow-up: Bo shipped." })).unwrap();
        let body = get(&last.id).unwrap().body;
        assert!(body.starts_with("Ana owns") && body.ends_with("Follow-up: Bo shipped."), "{body}");
        let made = run_tool("save_note", &json!({ "title": "Idea", "body": "A Today page" })).unwrap();
        assert!(made.contains("Idea"));
        assert!(run_tool("read_note", &json!({ "note_id": last.id })).unwrap().contains("Meeting: Weekly sync"));
        assert!(prompt_block().contains("3 notes"));

        // Ids are checked before they touch the disk.
        assert!(get("../secrets").is_none());
        assert!(delete(&mine.id));
        assert!(get(&mine.id).is_none());

        let _ = std::fs::remove_dir_all(&home);
        match prev {
            Some(p) => std::env::set_var("ZWORK_HOME", p),
            None => std::env::remove_var("ZWORK_HOME"),
        }
    }
}
