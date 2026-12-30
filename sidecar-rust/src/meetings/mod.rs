//! Meetings: record a meeting, transcribe it on this computer, and keep a
//! written-up note of it in `ZWORK_HOME/meetings/`.
//!
//! The microphone is captured by the app's window and posted here in chunks;
//! on macOS what the computer plays (the other people on a call) is captured
//! here too, through a Core Audio tap. Each side is its own track, which is how
//! the transcript tells "You" from "Others". After Stop, whisper.cpp turns the
//! tracks into text and the person's model writes the note.
//!
//! Recording and transcription follow Yogurt (https://github.com/FrigadeHQ/yogurt,
//! MIT, Copyright (c) 2026 Frigade), ported to Rust.

#[cfg(target_os = "macos")]
mod macos_tap;
#[cfg(target_os = "macos")]
use macos_tap as tap;
#[cfg(windows)]
mod windows_loopback;
#[cfg(windows)]
use windows_loopback as tap;
pub mod wav;
pub mod whisper;

use crate::notes::{self, Note, NoteSummary};
use axum::{
    body::Bytes,
    extract::{Path, Query},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use whisper::Segment;

/// Where meeting notes live, under the app's data folder. Change it here only.
pub const MEETINGS_DIR: &str = "meetings";
const MIC_FILE: &str = "me.wav";
const SYSTEM_FILE: &str = "them.wav";
const META_FILE: &str = "meta.json";

pub fn meetings_dir() -> PathBuf {
    let d = crate::paths::home_dir().join(MEETINGS_DIR);
    let _ = std::fs::create_dir_all(&d);
    d
}

fn note_path(id: &str) -> Option<PathBuf> {
    crate::paths::is_safe_id(id).then(|| meetings_dir().join(format!("{id}.md")))
}

/// A recording's audio until its note is written; kept if writing it up fails.
fn audio_dir(id: &str) -> Option<PathBuf> {
    crate::paths::is_safe_id(id).then(|| meetings_dir().join("audio").join(id))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ─── Store ───────────────────────────────────────────────────────────────────

/// Whether any meeting note exists. Cheap, and creates nothing.
pub fn any() -> bool {
    std::fs::read_dir(crate::paths::home_dir().join(MEETINGS_DIR))
        .map(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "md")))
        .unwrap_or(false)
}

pub fn all() -> Vec<Note> {
    let Ok(entries) = std::fs::read_dir(meetings_dir()) else { return Vec::new() };
    let mut list: Vec<Note> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|t| notes::parse(&t))
        .collect();
    list.sort_by_key(|n| std::cmp::Reverse(n.created_at));
    list
}

pub fn get(id: &str) -> Option<Note> {
    notes::parse(&std::fs::read_to_string(note_path(id)?).ok()?)
}

fn save(note: &Note) -> Result<(), String> {
    let path = note_path(&note.id).ok_or("bad meeting id")?;
    crate::paths::replace_file(&path, notes::render(note).as_bytes()).map_err(|e| e.to_string())
}

/// The person's own changes to a meeting's title or notes. A blank title keeps the old one.
fn update(id: &str, title: Option<&str>, body: Option<&str>) -> Result<Note, String> {
    let mut note = get(id).ok_or("No such meeting")?;
    if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
        note.title = t.chars().take(200).collect();
    }
    if let Some(b) = body {
        note.body = b.trim_end().to_string();
    }
    note.updated_at = now_ms();
    save(&note)?;
    Ok(note)
}

/// The recording of this calendar meeting, if one was made.
pub fn for_event(event_id: &str, start: &str) -> Option<String> {
    all().into_iter().find(|n| n.meeting.as_ref().is_some_and(|m| m.id == event_id && m.start == start)).map(|n| n.id)
}

pub fn search(query: &str, limit: usize) -> Vec<Note> {
    notes::rank(all(), query, limit)
}

// ─── Recording ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Meta {
    started_at: i64,
    #[serde(default)]
    ended_at: i64,
    /// The calendar meeting whose Record button was pressed; empty for a plain recording.
    #[serde(default)]
    event_id: String,
}

/// The macOS system-audio capture thread; on other systems there never is one.
struct SystemCapture {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

struct Recording {
    id: String,
    started_at: i64,
    event_id: String,
    system: Option<SystemCapture>,
}

#[derive(Debug, Clone, Serialize)]
struct Job {
    stage: &'static str,
    progress: i32,
    error: Option<String>,
}

static RECORDING: Mutex<Option<Recording>> = Mutex::new(None);
static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);
/// One write-up at a time: two Whisper runs at once would only slow both down.
static PROCESSING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn set_job(id: &str, job: Option<Job>) {
    let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    let map = jobs.get_or_insert_with(HashMap::new);
    match job {
        Some(j) => map.insert(id.to_string(), j),
        None => map.remove(id),
    };
}

fn job(id: &str) -> Option<Job> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(id).cloned())
}

#[cfg(any(target_os = "macos", windows))]
fn start_system_audio(path: PathBuf) -> Result<SystemCapture, String> {
    use std::time::Duration;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut tap = match tap::SystemTap::start() {
            Ok(t) => {
                let _ = tx.send(Ok(()));
                t
            }
            Err(e) => {
                let _ = tx.send(Err(e));
                return;
            }
        };
        loop {
            let last = flag.load(Ordering::Relaxed);
            let heard = tap.take();
            if !heard.is_empty() {
                if let Err(e) = wav::append_f32(&path, &wav::to_16k(&heard, tap.rate)) {
                    tracing::warn!("meeting system audio write failed: {e}");
                }
            }
            if last {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => Ok(SystemCapture { stop, thread }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("system audio didn't start in time".into()),
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn start_system_audio(_path: PathBuf) -> Result<SystemCapture, String> {
    Err("system audio is recorded on macOS and Windows only".into())
}

/// Start a recording, or return the one already running (a second click).
fn start(event_id: String) -> Result<(String, i64, bool), String> {
    let mut rec = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = rec.as_ref() {
        return Ok((r.id.clone(), r.started_at, r.system.is_some()));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let dir = audio_dir(&id).ok_or("bad id")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let started_at = now_ms();
    let meta = Meta { started_at, ended_at: 0, event_id: event_id.clone() };
    std::fs::write(dir.join(META_FILE), serde_json::to_vec(&meta).unwrap_or_default()).map_err(|e| e.to_string())?;
    let system = match start_system_audio(dir.join(SYSTEM_FILE)) {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::info!("meeting: recording the microphone only ({e})");
            None
        }
    };
    let on = system.is_some();
    *rec = Some(Recording { id: id.clone(), started_at, event_id, system });
    Ok((id, started_at, on))
}

/// Stop the running recording if it is `id`. Returns whether it was.
fn finish(id: &str) -> bool {
    let taken = {
        let mut rec = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
        if rec.as_ref().is_some_and(|r| r.id == id) {
            rec.take()
        } else {
            None
        }
    };
    let Some(r) = taken else { return false };
    if let Some(s) = r.system {
        s.stop.store(true, Ordering::Relaxed);
        let _ = s.thread.join();
    }
    if let Some(dir) = audio_dir(id) {
        let meta = Meta { started_at: r.started_at, ended_at: now_ms(), event_id: r.event_id };
        let _ = std::fs::write(dir.join(META_FILE), serde_json::to_vec(&meta).unwrap_or_default());
    }
    true
}

fn recording_id() -> Option<String> {
    RECORDING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.id.clone())
}

fn read_meta(id: &str) -> Option<Meta> {
    serde_json::from_slice(&std::fs::read(audio_dir(id)?.join(META_FILE)).ok()?).ok()
}

/// Recordings that have no note yet: being written up, failed, or left by a
/// quit mid-meeting. Never the one still recording.
fn pending() -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(meetings_dir().join("audio")) else { return Vec::new() };
    let live = recording_id();
    let mut out: Vec<(i64, Value)> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|id| crate::paths::is_safe_id(id) && Some(id) != live.as_ref())
        .filter_map(|id| {
            let meta = read_meta(&id)?;
            let j = job(&id);
            Some((
                meta.started_at,
                json!({
                    "id": id,
                    "started_at": meta.started_at,
                    "stage": j.as_ref().map(|j| j.stage),
                    "progress": j.as_ref().map(|j| j.progress),
                    "error": j.and_then(|j| j.error),
                }),
            ))
        })
        .collect();
    out.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    out.into_iter().map(|(_, v)| v).collect()
}

// ─── Writing it up ───────────────────────────────────────────────────────────

/// Merge the two tracks into one transcript, oldest first. With both tracks,
/// lines are labelled "You" (the microphone) and "Others" (what the computer
/// played). A microphone line that only repeats what came out of the speakers
/// at the same moment is the call's echo and is dropped.
fn merge(mic: Vec<Segment>, system: Vec<Segment>) -> Vec<(Option<&'static str>, Segment)> {
    if system.is_empty() {
        return mic.into_iter().map(|s| (None, s)).collect();
    }
    let words = |t: &str| -> Vec<String> {
        t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let echo = |m: &Segment| {
        let mine = words(&m.text);
        !mine.is_empty()
            && system.iter().any(|s| {
                let overlaps = s.start_ms <= m.end_ms + 1500 && m.start_ms <= s.end_ms + 1500;
                let theirs = words(&s.text);
                let shared = mine.iter().filter(|w| theirs.contains(w)).count();
                overlaps && shared * 10 >= mine.len() * 6
            })
    };
    let mut out: Vec<(Option<&'static str>, Segment)> =
        mic.iter().filter(|m| !echo(m)).cloned().map(|s| (Some("You"), s)).collect();
    out.extend(system.into_iter().map(|s| (Some("Others"), s)));
    out.sort_by_key(|(_, s)| s.start_ms);
    out
}

fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn transcript_text(lines: &[(Option<&'static str>, Segment)]) -> String {
    lines
        .iter()
        .map(|(who, s)| match who {
            Some(w) => format!("**{w}** ({}): {}", clock(s.start_ms), s.text),
            None => format!("({}) {}", clock(s.start_ms), s.text),
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

// The writing rules are adapted from Yogurt's note prompt (app/src/main/notes/enhance.ts,
// FrigadeHQ/yogurt, MIT), reshaped into the fixed sections zWork notes use.
const NOTE_SYSTEM: &str = r##"You write meeting notes from a transcript, so they read at a glance.
In the transcript, "You" is the person these notes are for (their microphone) and "Others" is everyone heard through the computer (the call). Lines with no label came from one microphone: credit something to a person only when the line itself makes clear who said it.

Reply in Markdown only, in the transcript's language, headings too. Start with "# " and a short, specific title (like "Acme renewal pricing", never "Meeting" or "Discussion"). Then these sections, in this order, with nothing before or after:
## Summary
Three to six sentences on what the meeting was about and where it landed.
## People
A "- " bullet per person named or speaking, with their role if it was said. Write "Not mentioned" if nobody is named.
## Decisions
A "- " bullet per decision, said plainly ("No paid placements for now"). Only what someone clearly decided or agreed to. Write "None recorded" otherwise.
## Action items
A "- [ ] " bullet for each thing someone said they would do after the meeting, as "- [ ] **Name:** what they will do, by when" (when only if it was said), "**You:**" for the person these notes are for, plain words for someone without a name ("**The designer:**"). Leave out what was already done during the meeting and ideas nobody agreed to. Write "None recorded" otherwise.

Rules:
- Notes are about the work: customers, deals and prices, numbers, plans, problems, launches, what was decided. Leave out small talk, greetings, jokes and talk about the call itself.
- Keep concrete details: names of people and companies, numbers, prices, dates, tools. Copy numbers, amounts and dates exactly as said; a guess ("about", "I think") stays a guess.
- Abbreviations stay as said; never turn one into a person.
- A calendar event, when given, says what the meeting was and who was invited. Spell invited people's names as the invite does, but only list someone under People if they were named or spoke.
- Cover the whole meeting, the end as well.
- Use only what was said. Never make anything up. Don't repeat the transcript."##;

/// Split the model's reply into a title and the rest.
fn split_title(reply: &str) -> (Option<String>, String) {
    let text = reply.trim().trim_start_matches("```markdown").trim_start_matches("```md").trim_matches('`').trim();
    let mut lines = text.lines();
    let first = lines.clone().find(|l| !l.trim().is_empty()).unwrap_or("");
    match first.trim().strip_prefix("# ") {
        Some(t) => {
            let rest: Vec<&str> = lines.by_ref().skip_while(|l| l.trim() != first.trim()).skip(1).collect();
            (Some(t.trim().chars().take(200).collect()), rest.join("\n").trim().to_string())
        }
        None => (None, text.to_string()),
    }
}

fn when(started_at: i64) -> chrono::DateTime<chrono::Local> {
    chrono::DateTime::from_timestamp_millis(started_at).unwrap_or_default().with_timezone(&chrono::Local)
}

/// Turn a stopped recording into a note. Keeps the audio if anything fails, so it can be tried again.
async fn process(id: String) {
    let _one_at_a_time = PROCESSING.lock().await;
    if get(&id).is_some() {
        return;
    }
    let result = write_up(&id).await;
    match result {
        Ok(()) => {
            set_job(&id, None);
            if let Some(dir) = audio_dir(&id) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        Err(e) => {
            tracing::warn!("meeting write-up failed: {e}");
            set_job(&id, Some(Job { stage: "failed", progress: 0, error: Some(e) }));
        }
    }
}

async fn write_up(id: &str) -> Result<(), String> {
    let dir = audio_dir(id).ok_or("bad meeting id")?;
    let meta = read_meta(id).ok_or("This recording's files are missing.")?;
    if !whisper::ready() {
        set_job(id, Some(Job { stage: "downloading", progress: 0, error: None }));
        whisper::wait_for_model().await?;
    }
    set_job(id, Some(Job { stage: "transcribing", progress: 0, error: None }));
    let read = |name: &str| wav::read(&dir.join(name)).unwrap_or_default();
    let (mic, system) = (read(MIC_FILE), read(SYSTEM_FILE));
    let total = (mic.len() + system.len()).max(1);
    let duration_ms = mic.len().max(system.len()) as i64 * 1000 / wav::RATE as i64;
    let mut tracks = Vec::new();
    let mut offset = 0usize;
    for samples in [mic, system] {
        let id2 = id.to_string();
        let (base, share) = (offset * 100 / total, samples.len() * 100 / total);
        offset += samples.len();
        let segments = tokio::task::spawn_blocking(move || {
            whisper::transcribe(&samples, move |pct| {
                let progress = (base + share * pct.clamp(0, 100) as usize / 100) as i32;
                set_job(&id2, Some(Job { stage: "transcribing", progress, error: None }));
            })
        })
        .await
        .map_err(|e| e.to_string())??;
        tracks.push(segments);
    }
    let system_segments = tracks.pop().unwrap_or_default();
    let mic_segments = tracks.pop().unwrap_or_default();
    let lines = merge(mic_segments, system_segments);

    let at = when(meta.started_at);
    let minutes = (duration_ms + 30_000) / 60_000;
    let date_line = format!("**Date:** {} · {}", at.format("%A, %B %-d, %Y, %-I:%M %p"), match minutes {
        0 => "under a minute".to_string(),
        1 => "1 minute".to_string(),
        m => format!("{m} minutes"),
    });
    // The calendar meeting it was recorded during names it and its people.
    let event = crate::today::meeting_at(meta.started_at, &meta.event_id).await;
    let fallback_title = event.as_ref().map(|e| e.title.clone()).unwrap_or_else(|| format!("Meeting on {}", at.format("%B %-d")));
    let invited = event
        .as_ref()
        .map(|e| {
            let names: Vec<&str> = e.attendees.iter().map(|p| if p.name.is_empty() { p.email.as_str() } else { p.name.as_str() }).collect();
            let who = if names.is_empty() { String::new() } else { format!("\nInvited: {}", names.join(", ")) };
            format!("Calendar event: {}{who}\n", e.title)
        })
        .unwrap_or_default();
    let (title, body) = if lines.is_empty() {
        (
            fallback_title,
            format!("{date_line}\n\nNo speech was picked up in this recording. If people were talking, check that the right microphone is chosen in your computer's sound settings."),
        )
    } else {
        set_job(id, Some(Job { stage: "writing", progress: 100, error: None }));
        let transcript = transcript_text(&lines);
        // shortcut: very long meetings are cut to their first ~60k characters for the summary; summarize in parts if that bites
        let for_model: String = transcript.chars().take(60_000).collect();
        let speakers = if lines.iter().any(|(w, _)| w.is_some()) {
            "\"You\" is the person who recorded; \"Others\" is everyone heard through the computer.\n"
        } else {
            ""
        };
        let prompt = format!("Recorded {}.\n{invited}{speakers}\nTranscript:\n{for_model}", at.format("%A, %B %-d, %Y, %-I:%M %p"));
        let (title, notes) = match crate::agent::harness_turn::complete_text(NOTE_SYSTEM, &prompt, 2_000).await {
            Ok(reply) => {
                let (t, rest) = split_title(&reply);
                (t.unwrap_or(fallback_title), rest)
            }
            Err(e) => (fallback_title, format!("zWork couldn't write a summary this time ({e}). The full transcript is below.")),
        };
        (title, format!("{date_line}\n\n{notes}\n\n## Transcript\n\n{transcript}"))
    };
    save(&Note {
        id: id.to_string(),
        title,
        body,
        created_at: meta.started_at,
        updated_at: now_ms(),
        meeting: event.map(|e| e.note_ref()),
        tags: vec!["meeting".into()],
    })
}

fn delete(id: &str) -> bool {
    if recording_id().as_deref() == Some(id) {
        finish(id);
    }
    set_job(id, None);
    let note = note_path(id).is_some_and(|p| std::fs::remove_file(p).is_ok());
    let audio = audio_dir(id).is_some_and(|p| std::fs::remove_dir_all(p).is_ok());
    note || audio
}

// ─── Agent ───────────────────────────────────────────────────────────────────

pub fn prompt_block() -> String {
    if !any() {
        return String::new();
    }
    let list = all();
    if list.is_empty() {
        return String::new();
    }
    let recent: Vec<String> = list
        .iter()
        .take(5)
        .map(|n| format!("- {} ({}, id {})", n.title, when(n.created_at).format("%b %-d"), n.id))
        .collect();
    format!(
        "\n\n## Meetings\nThe user records meetings in zWork ({} so far). Each has a summary, people, decisions, action items and the full transcript. \
         When they ask about a meeting, find it with `search_meetings` and read it with `read_meeting` before answering. Most recent:\n{}",
        list.len(),
        recent.join("\n")
    )
}

pub fn tool_schemas() -> Vec<Value> {
    vec![
        json!({
            "name": "search_meetings",
            "description": "Search the user's recorded meetings.\nReturns id, title, date and an excerpt. Empty query lists the newest.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Words to find in titles, notes and transcripts" },
                    "limit": { "type": "integer", "description": "Max meetings (default 10)" }
                }
            }
        }),
        json!({
            "name": "read_meeting",
            "description": "Read one recorded meeting in full.\nIts notes and transcript, by id from search_meetings.",
            "parameters": {
                "type": "object",
                "properties": { "meeting_id": { "type": "string" } },
                "required": ["meeting_id"]
            }
        }),
    ]
}

pub fn run_tool(name: &str, params: &Value) -> Result<String, String> {
    let arg = |k: &str| params.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    match name {
        "search_meetings" => {
            let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(10).clamp(1, 30) as usize;
            let found = search(&arg("query"), limit);
            if found.is_empty() {
                return Ok("No meetings match.".into());
            }
            Ok(found
                .iter()
                .map(|n| format!("- {} | {} | {} | {}", n.id, n.title, when(n.created_at).format("%a %b %-d %Y"), n.summary().excerpt))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "read_meeting" => {
            let m = get(&arg("meeting_id")).ok_or("No meeting with that id. Use search_meetings to find it.")?;
            Ok(format!("# {}\n\n{}", m.title, m.body))
        }
        _ => Err(format!("unknown meetings tool {name}")),
    }
}

// ─── HTTP ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    q: Option<String>,
}

pub async fn list_handler(Query(q): Query<ListQuery>) -> impl IntoResponse {
    let list: Vec<NoteSummary> = match q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(query) => search(query, 200).iter().map(Note::summary).collect(),
        None => all().iter().map(Note::summary).collect(),
    };
    Json(json!({ "meetings": list }))
}

pub async fn get_handler(Path(id): Path<String>) -> impl IntoResponse {
    match get(&id) {
        Some(m) => (StatusCode::OK, Json(json!({ "ok": true, "meeting": m }))),
        None => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "No such meeting" }))),
    }
}

pub async fn delete_handler(Path(id): Path<String>) -> impl IntoResponse {
    Json(json!({ "ok": delete(&id) }))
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
        Ok(m) => Json(json!({ "ok": true, "meeting": m })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

pub async fn status_handler() -> impl IntoResponse {
    let recording = RECORDING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| {
        json!({ "id": r.id, "started_at": r.started_at, "system_audio": r.system.is_some() })
    });
    Json(json!({
        "recording": recording,
        "pending": pending(),
        "model": {
            "ready": whisper::ready(),
            "bytes": whisper::MODEL_BYTES,
            "download": whisper::download_state(),
        },
    }))
}

#[derive(Deserialize)]
pub struct StartQuery {
    /// The calendar meeting to file the recording under.
    #[serde(default)]
    event: String,
}

pub async fn start_handler(Query(q): Query<StartQuery>) -> impl IntoResponse {
    // the system-audio tap can block for a moment while macOS asks for permission
    match tokio::task::spawn_blocking(move || start(q.event)).await.map_err(|e| e.to_string()).and_then(|r| r) {
        Ok((id, started_at, system_audio)) => {
            // fetch the model while the meeting runs, so it's ready by Stop
            whisper::ensure_download();
            (StatusCode::OK, Json(json!({ "ok": true, "id": id, "started_at": started_at, "system_audio": system_audio })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))),
    }
}

/// A chunk of microphone audio: 16 kHz mono 16-bit little-endian samples.
pub async fn audio_handler(Path(id): Path<String>, body: Bytes) -> impl IntoResponse {
    if recording_id().as_deref() != Some(id.as_str()) {
        return (StatusCode::CONFLICT, Json(json!({ "ok": false, "error": "That recording has stopped." })));
    }
    let Some(dir) = audio_dir(&id) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "bad id" })));
    };
    match wav::append_pcm16(&dir.join(MIC_FILE), &body) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

pub async fn stop_handler(Path(id): Path<String>) -> impl IntoResponse {
    let stopped = tokio::task::spawn_blocking({
        let id = id.clone();
        move || finish(&id)
    })
    .await
    .unwrap_or(false);
    if !stopped {
        return Json(json!({ "ok": false, "error": "That recording isn't running." }));
    }
    set_job(&id, Some(Job { stage: "transcribing", progress: 0, error: None }));
    tokio::spawn(process(id));
    Json(json!({ "ok": true }))
}

/// Try a recording's write-up again (after a failure, or one left by a quit).
pub async fn process_handler(Path(id): Path<String>) -> impl IntoResponse {
    if read_meta(&id).is_none() || recording_id().as_deref() == Some(id.as_str()) {
        return Json(json!({ "ok": false, "error": "There's no stopped recording with that id." }));
    }
    set_job(&id, Some(Job { stage: "transcribing", progress: 0, error: None }));
    tokio::spawn(process(id));
    Json(json!({ "ok": true }))
}

pub async fn model_handler() -> impl IntoResponse {
    whisper::ensure_download();
    Json(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start_ms: i64, end_ms: i64, text: &str) -> Segment {
        Segment { start_ms, end_ms, text: text.into() }
    }

    #[test]
    fn merge_labels_sides_and_drops_echo() {
        let mic = vec![seg(0, 2000, "Hi everyone, thanks for joining"), seg(5200, 7000, "can you hear me okay")];
        let system = vec![seg(5000, 7000, "Can you hear me okay?"), seg(8000, 9000, "Yes, loud and clear")];
        let lines = merge(mic, system);
        let text: Vec<String> = lines.iter().map(|(w, s)| format!("{}:{}", w.unwrap(), s.text)).collect();
        assert_eq!(text, ["You:Hi everyone, thanks for joining", "Others:Can you hear me okay?", "Others:Yes, loud and clear"]);
    }

    #[test]
    fn mic_only_has_no_labels() {
        let lines = merge(vec![seg(61_000, 62_000, "Just me")], vec![]);
        assert_eq!(transcript_text(&lines), "(00:01:01) Just me");
    }

    #[test]
    fn title_comes_from_the_first_heading() {
        let (t, rest) = split_title("```markdown\n# Budget review\n\n## Summary\nWe agreed.\n```");
        assert_eq!(t.as_deref(), Some("Budget review"));
        assert_eq!(rest, "## Summary\nWe agreed.");
        assert_eq!(split_title("No heading here").0, None);
    }

    #[tokio::test]
    async fn recording_becomes_a_note_with_a_transcript() {
        let _env = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = std::env::temp_dir().join(format!("zwork-meetings-{}", uuid::Uuid::new_v4().simple()));
        let (prev_home, prev_fake) = (std::env::var_os("ZWORK_HOME"), std::env::var_os("ZWORK_FAKE_TRANSCRIPT"));
        std::env::set_var("ZWORK_HOME", &home);
        std::env::set_var("ZWORK_FAKE_TRANSCRIPT", "We decided to ship on Friday.");

        let (id, _, _) = start(String::new()).unwrap();
        assert_eq!(start(String::new()).unwrap().0, id, "a second start returns the same recording");
        // a second of a quiet tone from the "microphone"
        let tone: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.2).collect();
        wav::append_f32(&audio_dir(&id).unwrap().join(MIC_FILE), &tone).unwrap();
        assert!(finish(&id));
        assert!(!finish(&id), "stopping twice is harmless");
        assert_eq!(pending().len(), 1);

        // no model is configured in the test home, so the note keeps the transcript and says why
        process(id.clone()).await;
        let m = get(&id).expect("note written");
        assert!(m.title.starts_with("Meeting on "));
        assert!(m.body.contains("**Date:**"));
        assert!(m.body.contains("## Transcript\n\n(00:00:00) We decided to ship on Friday."));
        assert!(audio_dir(&id).is_some_and(|d| !d.exists()), "audio is deleted once the note is written");
        assert!(pending().is_empty());
        assert_eq!(search("friday", 10).len(), 1);
        assert!(run_tool("read_meeting", &json!({ "meeting_id": id })).unwrap().contains("ship on Friday"));
        assert!(note_path("../etc").is_none());

        // The person can fix the title and notes; a blank title keeps the old one.
        let edited = update(&id, Some("  Budget call  "), Some("## Summary\nWe agreed on $40k.\n\n")).unwrap();
        assert_eq!((edited.title.as_str(), edited.body.as_str()), ("Budget call", "## Summary\nWe agreed on $40k."));
        assert_eq!(get(&id).unwrap().title, "Budget call");
        assert_eq!(update(&id, Some(" "), None).unwrap().title, "Budget call");
        assert!(update("missing", Some("x"), None).is_err());

        assert!(delete(&id));
        assert!(all().is_empty());

        match prev_home {
            Some(v) => std::env::set_var("ZWORK_HOME", v),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        match prev_fake {
            Some(v) => std::env::set_var("ZWORK_FAKE_TRANSCRIPT", v),
            None => std::env::remove_var("ZWORK_FAKE_TRANSCRIPT"),
        }
        let _ = std::fs::remove_dir_all(home);
    }
}
