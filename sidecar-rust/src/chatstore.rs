use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use crate::paths::chats_dir;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ChatMessage {
    pub id: String,
    pub role: String, // "user" | "assistant" | "system"
    pub content: Value,
    pub created_at: u64,
    #[serde(default)]
    pub activities: Vec<Value>,
    /// Compact trace of the tool calls made during this assistant turn:
    /// (tool name, brief args summary, one-line result digest) per call.
    /// Persisted so a NEW run can rebuild "what was done earlier in this
    /// chat" without storing raw tool_use/tool_result blocks.
    #[serde(default)]
    pub tool_trace: Vec<Value>,
    /// Token/cost usage for this assistant run (camelCase harness `Usage`
    /// JSON). Written once per assistant message with the running total,
    /// so the last write equals the run's total.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Value>,
    /// What this row's own model calls cost (deltas, not the run total), and
    /// who bills for them. Settings → Usage adds these up per month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<RowSpend>,
    /// In a crew group chat: the id of the member who wrote this reply.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub speaker: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub crew_id: String,
    /// A crew group chat: the members (1 to 4). `crew_id` then holds whoever
    /// answered last. Empty for every other chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crew_ids: Vec<String>,
    #[serde(default)]
    pub compacted_summary: String,
    #[serde(default)]
    pub compaction_cursor: u64,
    /// `"chat"` (interactive, user-initiated — default) or `"automation"`
    /// (a scheduled-task run). The frontend filters `automation` chats out of
    /// the main chat list; they surface inside the scheduled task's run history.
    #[serde(default = "default_chat_kind")]
    pub kind: String,
    /// Set on a chat created by [`fork_chat`]: the source chat id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_chat_id: Option<String>,
    /// Message id in the parent the fork was taken at (display metadata).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_at_message_id: Option<String>,
    /// Rewound tails kept for restore. Non-destructive truncate appends here
    /// (pi: branches over the entry tree — the flat view keeps one active
    /// path and stashes diverged tails as branch records).
    #[serde(default)]
    pub branches: Vec<BranchRecord>,
    /// Cumulative usage across all runs in this chat (camelCase harness
    /// `Usage` JSON). Unlike cloud analytics this covers BYOK / claude_code /
    /// Ollama turns too, because the sidecar sees every request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_totals: Option<Value>,
}

/// One assistant row's share of what a run cost (see `ChatMessage::spend`).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct RowSpend {
    /// US dollars at list price (`pricing.rs`).
    pub cost: f64,
    pub tokens: u64,
    /// Provider of the last call (`zwork_router`, `chatgpt_plan`, `anthropic`…).
    /// shortcut: a run that switches to a backup on another provider is filed under the last one; split per call if that matters.
    #[serde(default)]
    pub provider: String,
    /// Some call used tokens with no known price, so `cost` is short.
    #[serde(default)]
    pub unpriced: bool,
    /// Model of the last call, as the provider names it. Empty on rows saved before it existed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
}

fn default_chat_kind() -> String { "chat".to_string() }

/// A diverged tail parked by a rewind (non-destructive truncate). Restoring
/// it swaps it back in as the active tail, parking the current tail in turn.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct BranchRecord {
    pub id: String,
    pub created_at: u64,
    /// The message the rewind kept — the branch's messages continue after it.
    /// Empty when the branch starts at the chat's first message.
    pub from_message_id: String,
    pub messages: Vec<ChatMessage>,
}

fn chat_file_path(chat_id: &str) -> PathBuf {
    chats_dir().join(format!("{}.json", chat_id))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn uid() -> String {
    Uuid::new_v4().simple().to_string()
}

pub fn create(title: &str, model: &str, project_id: &str) -> Chat {
    create_kind(title, model, project_id, "chat")
}

/// Create a chat with an explicit kind. Use `"automation"` for scheduled-task
/// runs so they can be filtered out of the main chat list.
pub fn create_kind(title: &str, model: &str, project_id: &str, kind: &str) -> Chat {
    let now = now_ms();
    let c = Chat {
        id: uid(),
        title: title.to_string(),
        created_at: now,
        updated_at: now,
        messages: Vec::new(),
        model: model.to_string(),
        project_id: project_id.to_string(),
        crew_id: String::new(),
        crew_ids: Vec::new(),
        compacted_summary: String::new(),
        compaction_cursor: 0,
        kind: kind.to_string(),
        parent_chat_id: None,
        forked_at_message_id: None,
        branches: Vec::new(),
        usage_totals: None,
    };
    save(&c);
    c
}

pub fn list_all() -> Vec<Value> {
    let mut out = Vec::new();
    let dir = chats_dir();
    let shared: std::collections::HashSet<String> = crate::rooms::load_links().into_iter().map(|l| l.chat_id).collect();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map_or(false, |ext| ext == "json") {
                if let Ok(content) = fs::read_to_string(&path) {
                    if let Ok(d) = serde_json::from_str::<Value>(&content) {
                        let id = d.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let title = d.get("title").and_then(|v| v.as_str()).unwrap_or("Untitled").to_string();
                        let created_at = d.get("created_at").and_then(|v| v.as_u64()).unwrap_or(0);
                        let updated_at = d.get("updated_at").and_then(|v| v.as_u64()).unwrap_or(0);
                        let messages = d.get("messages").and_then(|v| v.as_array());
                        let message_count = messages.map_or(0, |a| a.len());
                        let model = d.get("model").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let project_id = d.get("project_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let crew_id = d.get("crew_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let crew_ids = d.get("crew_ids").cloned().unwrap_or(serde_json::json!([]));
                        let kind = d.get("kind").and_then(|v| v.as_str()).unwrap_or("chat").to_string();
                        let preview = messages
                            .and_then(|a| preview_for_summary(a))
                            .unwrap_or_default();

                        // A group chat's row shows whoever spoke last: (speaker crew id or "" for the user, snippet).
                        let (last_speaker, last_preview) = if crew_ids.as_array().is_some_and(|a| !a.is_empty()) || shared.contains(&id) {
                            last_say(messages.map(|a| a.as_slice()).unwrap_or(&[]))
                        } else {
                            (String::new(), String::new())
                        };

                        out.push(serde_json::json!({
                            "id": id,
                            "last_speaker": last_speaker,
                            "last_preview": last_preview,
                            "title": title,
                            "created_at": created_at,
                            "updated_at": updated_at,
                            "message_count": message_count,
                            "model": model,
                            "project_id": project_id,
                            "crew_id": crew_id,
                            "crew_ids": crew_ids,
                            "kind": kind,
                            "preview": preview
                        }));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let a_time = a.get("updated_at").and_then(|v| v.as_u64()).unwrap_or(0);
        let b_time = b.get("updated_at").and_then(|v| v.as_u64()).unwrap_or(0);
        b_time.cmp(&a_time)
    });
    out
}

/// Build a short (~140 char) plaintext preview for the chat list. Prefers the
/// most recent user message; falls back to the most recent assistant message.
/// Used by SearchModal to match against message content, not just titles.
/// The latest user or assistant message of a group chat as (speaker crew id, "room:Kim" for
/// someone in a shared group, or "" for the user; snippet).
fn last_say(messages: &[Value]) -> (String, String) {
    for m in messages.iter().rev() {
        let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        let text = content_to_text(m.get("content").unwrap_or(&Value::Null));
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        // "" means you wrote it; a reply with no known speaker is "?" so the row never says "You".
        let said = m.get("speaker").and_then(|v| v.as_str()).unwrap_or("");
        let speaker = if role == "assistant" {
            if said.is_empty() { "?" } else { said }.to_string()
        } else if said.starts_with(crate::rooms::SPEAKER_PREFIX) {
            said.to_string()
        } else {
            String::new()
        };
        let cut: String = text.chars().take(140).collect();
        return (speaker, if text.chars().count() > 140 { format!("{cut}…") } else { cut });
    }
    (String::new(), String::new())
}

fn preview_for_summary(messages: &[Value]) -> Option<String> {
    /// Flatten a message's `content` (which may be a string or an array of
    /// {type:"text", text:...} blocks) into a single trimmed string.
    fn text_from_content(content: &Value) -> String {
        match content {
            Value::String(s) => s.clone(),
            Value::Array(arr) => arr
                .iter()
                .filter_map(|block| {
                    block
                        .get("type")
                        .and_then(|t| t.as_str())
                        .filter(|t| *t == "text")
                        .and_then(|_| block.get("text").and_then(|t| t.as_str()))
                        .map(|s| s.to_string())
                })
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        }
    }

    /// Collapse whitespace and cap at `max` chars on a word boundary.
    fn truncate(s: &str, max: usize) -> String {
        let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.chars().count() <= max {
            return collapsed;
        }
        let head: String = collapsed.chars().take(max).collect();
        // Walk back to the last space so we don't cut mid-word.
        match head.rfind(' ') {
            Some(i) if i > 0 => format!("{}…", &collapsed[..i]),
            _ => format!("{}…", head),
        }
    }

    let user_text = messages
        .iter()
        .rev()
        .find(|m| m.get("role").and_then(|r| r.as_str()) == Some("user"))
        .and_then(|m| m.get("content"))
        .map(|c| text_from_content(c))
        .filter(|s| !s.is_empty());
    let text = user_text.or_else(|| {
        messages
            .iter()
            .rev()
            .find(|m| m.get("role").and_then(|r| r.as_str()) == Some("assistant"))
            .and_then(|m| m.get("content"))
            .map(|c| text_from_content(c))
            .filter(|s| !s.is_empty())
    })?;
    let trimmed = truncate(&text, 140);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// One lock for every read-modify-write of a chat file. Without it a rename,
/// a card answer or a title landing between a save's read and write is
/// overwritten by it. Take it around `get` + change + `save`, never around
/// slow work or an await.
pub fn chat_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn get(chat_id: &str) -> Option<Chat> {
    let p = chat_file_path(chat_id);
    if !p.exists() {
        return None;
    }
    let content = fs::read_to_string(p).ok()?;
    serde_json::from_str(&content).ok()
}

pub fn save(chat: &Chat) {
    let p = chat_file_path(&chat.id);
    if let Ok(content) = serde_json::to_string_pretty(chat) {
        if let Err(e) = crate::paths::replace_file(&p, content.as_bytes()) {
            tracing::warn!("could not save {}: {e}", p.display());
        }
    }
}

pub fn delete(chat_id: &str) -> bool {
    let _lock = chat_lock();
    let p = chat_file_path(chat_id);
    if p.exists() {
        fs::remove_file(p).is_ok()
    } else {
        false
    }
}

pub fn rename(chat_id: &str, title: &str) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    c.title = title.to_string();
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

/// Rename a chat only if it still has `expected` as its title (the user may
/// have renamed it meanwhile).
pub fn rename_if_title(chat_id: &str, expected: &str, title: &str) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    if c.title != expected {
        return None;
    }
    c.title = title.to_string();
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

/// The model a chat goes on with is the one last used in it.
pub fn set_model(chat_id: &str, model: &str) {
    let _lock = chat_lock();
    let Some(mut c) = get(chat_id) else { return };
    if model.is_empty() || c.model == model {
        return;
    }
    c.model = model.to_string();
    save(&c);
}

/// Extract displayable plain text from a stored message `content` value.
///
/// `content` is normally a JSON string, but older chats stored Anthropic
/// content blocks — either a single `{type,text}` object or an array of them
/// — which the frontend cannot render (React #31: "object with keys {text,
/// type}") and which `as_str()` cannot read. This normalizes every shape to a
/// plain string so display, auto-titling, and de-dup all compare text.
pub fn content_to_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|b| {
                if b.get("type").and_then(|t| t.as_str()) == Some("text") {
                    b.get("text").and_then(|t| t.as_str()).map(str::to_string)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(_) => {
            if v.get("type").and_then(|t| t.as_str()) == Some("text") {
                v.get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

/// A past chat that matches a [`search`], with a few excerpts around the hits.
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub updated_at: u64,
    pub kind: String,
    pub excerpts: Vec<String>,
    score: usize,
}

/// Past chats (other than `exclude_id`) whose title or messages contain every
/// word of `query`, case-insensitive; most matches first, then most recent.
// shortcut: reads every chat file per search; move to an SQLite FTS5 index if this gets slow with thousands of chats.
pub fn search(query: &str, exclude_id: &str, limit: usize) -> Vec<SearchHit> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for entry in fs::read_dir(chats_dir()).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(chat) = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Chat>(&s).ok()) else {
            continue;
        };
        if chat.id == exclude_id {
            continue;
        }
        let texts: Vec<(&str, String)> = chat
            .messages
            .iter()
            .filter(|m| m.role == "user" || m.role == "assistant")
            .map(|m| (m.role.as_str(), content_to_text(&m.content)))
            .collect();
        let lower: Vec<String> = texts.iter().map(|(_, t)| t.to_lowercase()).collect();
        let title = chat.title.to_lowercase();
        if !terms.iter().all(|t| title.contains(t) || lower.iter().any(|l| l.contains(t))) {
            continue;
        }
        let score = terms
            .iter()
            .map(|t| title.matches(t.as_str()).count() * 3 + lower.iter().map(|l| l.matches(t.as_str()).count()).sum::<usize>())
            .sum();
        let excerpts = texts
            .iter()
            .zip(&lower)
            .filter_map(|((role, text), l)| {
                let at = terms.iter().filter_map(|t| l.find(t.as_str())).min()?;
                // Char index in the lowercased text; case folding rarely changes
                // lengths, and the window is clamped, so a small shift is harmless.
                let at = l[..at].chars().count();
                let chars: Vec<char> = text.chars().collect();
                let start = at.saturating_sub(80).min(chars.len());
                let end = (at + 160).min(chars.len());
                let body: String = chars[start..end].iter().collect();
                let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
                let who = if *role == "user" { "User" } else { "Assistant" };
                Some(format!("{who}: {}{body}{}", if start > 0 { "…" } else { "" }, if end < chars.len() { "…" } else { "" }))
            })
            .take(3)
            .collect();
        hits.push(SearchHit { id: chat.id, title: chat.title, updated_at: chat.updated_at, kind: chat.kind, excerpts, score });
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then(b.updated_at.cmp(&a.updated_at)));
    hits.truncate(limit);
    hits
}

/// A past chat as plain text, for reading one [`search`] hit in full.
pub fn transcript(chat_id: &str) -> Option<String> {
    // The id comes from the model; keep it to a bare file name.
    if chat_id.is_empty() || !chat_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let chat = get(chat_id)?;
    let mut out = format!("# {}\n", chat.title);
    for m in chat.messages.iter().filter(|m| m.role == "user" || m.role == "assistant") {
        let who = if m.role == "user" { "User" } else { "Assistant" };
        out.push_str(&format!("\n{who}: {}\n", content_to_text(&m.content).trim()));
    }
    Some(out)
}

/// The provisional title for a chat: its first line, cut at a word
/// boundary. The agent replaces it with a model-written one shortly after.
pub fn auto_title(text: &str) -> String {
    const MAX: usize = 60;
    let first_line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    // Count chars, not bytes, so emoji/CJK first lines don't panic.
    if first_line.chars().count() <= MAX {
        return first_line.to_string();
    }
    let cut: String = first_line.chars().take(MAX).collect();
    let cut = match cut.rfind(char::is_whitespace) {
        Some(i) if i > MAX / 2 => &cut[..i],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == '.'))
}

pub fn append_message(chat_id: &str, role: &str, content: Value) -> Option<ChatMessage> {
    append_message_as(chat_id, role, content, None)
}

/// Like `append_message`; in a group chat an assistant row is stamped with `speaker`
/// (the member this turn was given), falling back to the chat's current member.
pub fn append_message_as(chat_id: &str, role: &str, content: Value, speaker: Option<&str>) -> Option<ChatMessage> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    let msg = ChatMessage {
        id: uid(),
        role: role.to_string(),
        content: content.clone(),
        created_at: now_ms(),
        activities: Vec::new(),
        tool_trace: Vec::new(),
        usage: None,
        spend: None,
        speaker: if role == "assistant" && !c.crew_ids.is_empty() { speaker.map_or_else(|| c.crew_id.clone(), str::to_string) } else { String::new() },
    };
    
    c.messages.push(msg.clone());
    c.updated_at = msg.created_at;
    
    // Auto-title from first user message
    if c.title == "New chat" && role == "user" {
        let txt = content_to_text(&content);
        if !txt.is_empty() {
            let title = auto_title(&txt);
            if !title.is_empty() {
                c.title = title;
            }
        }
    }
    
    save(&c);
    Some(msg)
}

/// Save a compaction summary of rows `..cursor`, so the next turn starts from it
/// instead of summarizing the same rows again (THE-101).
pub fn set_compaction(chat_id: &str, summary: &str, cursor: usize) {
    let _lock = chat_lock();
    let Some(mut c) = get(chat_id) else { return };
    if cursor > c.messages.len() {
        return;
    }
    c.compacted_summary = summary.to_string();
    c.compaction_cursor = cursor as u64;
    save(&c);
}

/// The saved summary covers rows `..compaction_cursor`; a change at or before
/// row `changed` makes it stale.
fn forget_compaction_from(c: &mut Chat, changed: usize) {
    if (changed as u64) < c.compaction_cursor {
        c.compacted_summary.clear();
        c.compaction_cursor = 0;
    }
}

pub fn update_message(
    chat_id: &str,
    message_id: &str,
    content: Option<Value>,
    activities: Option<Vec<Value>>,
) -> Option<ChatMessage> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    let mut changed = usize::MAX;
    let mut updated = None;
    for (i, msg) in c.messages.iter_mut().enumerate() {
        if msg.id == message_id {
            if let Some(ref val) = content {
                msg.content = val.clone();
                changed = i;
            }
            if let Some(ref acts) = activities {
                msg.activities = acts.clone();
            }
            updated = Some(msg.clone());
            break;
        }
    }
    forget_compaction_from(&mut c, changed);
    if updated.is_some() {
        c.updated_at = now_ms();
        save(&c);
    }
    updated
}

/// Record usage for one assistant message: the message row stores the run's
/// running total (last write = run total), while `delta` — this message's
/// own usage — is merged into the chat's cumulative totals. One load+save.
pub fn record_usage(
    chat_id: &str,
    message_id: &str,
    running_total: &crate::harness::types::Usage,
    delta: &crate::harness::types::Usage,
    provider: &str,
    model: &str,
) -> Option<()> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    let mut found = false;
    for msg in &mut c.messages {
        if msg.id == message_id {
            msg.usage = Some(serde_json::to_value(running_total).ok()?);
            let spend = msg.spend.get_or_insert_with(RowSpend::default);
            spend.cost += delta.cost.total;
            spend.tokens += delta.total_tokens;
            spend.provider = provider.to_string();
            spend.model = model.to_string();
            spend.unpriced |= delta.total_tokens > 0 && delta.cost.total == 0.0;
            found = true;
            break;
        }
    }
    if !found {
        return None;
    }
    let existing: crate::harness::types::Usage = c
        .usage_totals
        .as_ref()
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let totals = existing.add(delta);
    c.usage_totals = serde_json::to_value(totals).ok();
    c.updated_at = now_ms();
    save(&c);
    Some(())
}

/// Replace a group chat's members (the first one is the chat's default member).
pub fn set_members(chat_id: &str, crew_ids: Vec<String>) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    c.crew_id = crew_ids.first().cloned().unwrap_or_default();
    c.crew_ids = crew_ids;
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

#[allow(dead_code)]
pub fn set_project(chat_id: &str, project_id: &str) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    c.project_id = project_id.to_string();
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

/// Cap on one trace entry's args summary / result digest (chars). Keeps a
/// turn's trace ~1–2 KB even with chatty tools.
const TRACE_ARGS_CAP: usize = 120;
const TRACE_DIGEST_CAP: usize = 200;
/// Caps on the full call input and result kept for the next turn's history
/// (chars). Long results keep their start; the model can run the tool again.
const TRACE_INPUT_CAP: usize = 4_000;
const TRACE_OUTPUT_CAP: usize = 4_000;
/// Cap on the rendered "Work done so far" block (chars). Tail-biased: recent
/// work matters most.
const TRACE_BLOCK_CAP: usize = 4_000;

/// Collapse whitespace and cap at `max` chars (char-boundary safe).
fn trace_clip(s: &str, max: usize) -> String {
    let collapsed: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max {
        return collapsed;
    }
    let head: String = collapsed.chars().take(max).collect();
    format!("{}…", head.trim_end())
}

/// Build one capped tool-trace entry: tool name, brief args summary, and a
/// one-line result digest. Provider-agnostic plain data — not a tool_use
/// block — so it works on every wire shape.
///
/// `input` and `output` hold the call itself (capped) so the next turn's
/// history replays real tool calls and results (THE-87).
pub fn tool_trace_entry(name: &str, params: &Value, ok: bool, result: &str) -> Value {
    let raw = params.to_string();
    let input = if raw.chars().count() <= TRACE_INPUT_CAP {
        params.clone()
    } else {
        serde_json::json!({ "clipped": cut(&raw, TRACE_INPUT_CAP) })
    };
    serde_json::json!({
        "name": name,
        "args": trace_clip(&raw, TRACE_ARGS_CAP),
        "ok": ok,
        "digest": trace_clip(result, TRACE_DIGEST_CAP),
        "input": input,
        "output": cut(result, TRACE_OUTPUT_CAP),
    })
}

/// The first `max` chars, with a note when something was cut.
fn cut(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        None => s.to_string(),
        Some((i, _)) => format!("{}\n[…cut; run the tool again for the rest]", &s[..i]),
    }
}

/// Append a turn's tool-trace entries to the assistant message that produced
/// them. One assistant message spans the whole run, so each executor turn
/// appends its batch as it completes.
pub fn append_tool_trace(chat_id: &str, message_id: &str, entries: Vec<Value>) -> Option<ChatMessage> {
    let _lock = chat_lock();
    if entries.is_empty() {
        return None;
    }
    let mut c = get(chat_id)?;
    let mut updated = None;
    for msg in &mut c.messages {
        if msg.id == message_id {
            msg.tool_trace.extend(entries);
            updated = Some(msg.clone());
            break;
        }
    }
    if updated.is_some() {
        c.updated_at = now_ms();
        save(&c);
    }
    updated
}

/// Render the tool traces persisted on prior messages as a compact
/// "Work done so far" block for history rebuild. Digest-only plain text
/// (never real tool_use blocks), tail-biased to ~4 KB. Returns None when no
/// prior turn recorded any tool work.
pub fn render_tool_traces(messages: &[ChatMessage]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    for msg in messages {
        if msg.role != "assistant" {
            continue;
        }
        // Newer entries go back to the model as real tool calls instead.
        for entry in msg.tool_trace.iter().filter(|e| e.get("input").is_none()) {
            let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
            let args = entry.get("args").and_then(|v| v.as_str()).unwrap_or("");
            let ok = entry.get("ok").and_then(|v| v.as_bool()).unwrap_or(true);
            let digest = entry.get("digest").and_then(|v| v.as_str()).unwrap_or("");
            let status = if ok { "ok" } else { "FAILED" };
            if digest.is_empty() {
                lines.push(format!("- `{}` {} → {}", name, args, status));
            } else {
                lines.push(format!("- `{}` {} → {} — \"{}\"", name, args, status, digest));
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    // Tail-biased cap: drop the OLDEST work first.
    let mut total: usize = lines.iter().map(|l| l.len() + 1).sum();
    let mut start = 0usize;
    while total > TRACE_BLOCK_CAP && start < lines.len() - 1 {
        total -= lines[start].len() + 1;
        start += 1;
    }
    let mut block = String::from(
        "## Work done so far\n\
         Earlier turns in this chat already ran these tools (digest only — \
         re-run a tool if you need its full output):\n",
    );
    if start > 0 {
        block.push_str(&format!("- […{} earlier tool call(s) omitted]\n", start));
    }
    block.push_str(&lines[start..].join("\n"));
    Some(block)
}

/// Remove all messages after the given message_id, optionally updating that
/// message's content. Non-destructive: the dropped tail is parked as a
/// [`BranchRecord`] for later restore.
pub fn truncate_at_message(chat_id: &str, message_id: &str, content: Option<Value>) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    let pos = c.messages.iter().position(|m| m.id == message_id)?;
    if let Some(ref val) = content {
        c.messages[pos].content = val.clone();
    }
    forget_compaction_from(&mut c, if content.is_some() { pos } else { pos + 1 });
    let tail: Vec<ChatMessage> = c.messages.split_off(pos + 1);
    if !tail.is_empty() {
        c.branches.push(BranchRecord {
            id: uid(),
            created_at: now_ms(),
            from_message_id: message_id.to_string(),
            messages: tail,
        });
    }
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

/// Roll the chat back to just before a user message: that message and
/// everything after it leave the active history (and so the model's
/// context — history is rebuilt from these rows on every run). The dropped
/// tail is parked as a [`BranchRecord`] so the Versions picker can bring it
/// back. Used by "edit message": the edited text is then sent as a fresh turn.
///
/// The app's local message ids can lag the stored ones, so when `message_id`
/// isn't found, `fallback` locates the message as the Nth user message
/// (0-based) whose text matches.
pub fn rewind_before_message(chat_id: &str, message_id: &str, fallback: Option<(usize, &str)>) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    let pos = c.messages.iter().position(|m| m.id == message_id).or_else(|| {
        let (ordinal, text) = fallback?;
        let (idx, m) = c.messages.iter().enumerate().filter(|(_, m)| m.role == "user").nth(ordinal)?;
        (content_to_text(&m.content).trim() == text.trim()).then_some(idx)
    })?;
    if c.messages[pos].role != "user" {
        return None;
    }
    let from_message_id = if pos == 0 { String::new() } else { c.messages[pos - 1].id.clone() };
    let tail: Vec<ChatMessage> = c.messages.split_off(pos);
    c.branches.push(BranchRecord { id: uid(), created_at: now_ms(), from_message_id, messages: tail });
    forget_compaction_from(&mut c, pos);
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

/// Fork a chat: copy messages up to (and including, unless `before`)
/// `at_message_id` into a new chat. The source is untouched. Usage totals
/// are NOT copied (pi: forks start with a zeroed ledger).
pub fn fork_chat(chat_id: &str, at_message_id: Option<&str>, before: bool) -> Option<Chat> {
    let source = get(chat_id)?;
    let pos = match at_message_id {
        Some(id) => source.messages.iter().position(|m| m.id == id)?,
        None => source.messages.len().checked_sub(1)?,
    };
    let cut = if before { pos } else { pos + 1 };
    let now = now_ms();
    let forked = Chat {
        id: uid(),
        title: format!("Fork of {}", source.title),
        created_at: now,
        updated_at: now,
        messages: source.messages[..cut].to_vec(),
        model: source.model.clone(),
        project_id: source.project_id.clone(),
        crew_id: source.crew_id.clone(),
        crew_ids: source.crew_ids.clone(),
        // The summary only carries over when the fork keeps every row it covers.
        compacted_summary: if source.compaction_cursor <= cut as u64 { source.compacted_summary.clone() } else { String::new() },
        compaction_cursor: if source.compaction_cursor <= cut as u64 { source.compaction_cursor } else { 0 },
        kind: "chat".to_string(),
        parent_chat_id: Some(source.id.clone()),
        forked_at_message_id: at_message_id.map(String::from),
        branches: Vec::new(),
        usage_totals: None,
    };
    save(&forked);
    Some(forked)
}

/// Restore a parked branch tail: the active tail after the branch point is
/// parked as a new branch record, and the branch's messages are appended
/// back as the active tail. Returns the updated chat.
pub fn restore_branch(chat_id: &str, branch_id: &str) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    let index = c.branches.iter().position(|b| b.id == branch_id)?;
    let branch = c.branches.remove(index);
    // An empty branch point means the branch starts at the first message.
    let cut = if branch.from_message_id.is_empty() {
        0
    } else {
        c.messages.iter().position(|m| m.id == branch.from_message_id)? + 1
    };
    forget_compaction_from(&mut c, cut);
    let tail: Vec<ChatMessage> = c.messages.split_off(cut);
    if !tail.is_empty() {
        c.branches.push(BranchRecord {
            id: uid(),
            created_at: now_ms(),
            from_message_id: branch.from_message_id.clone(),
            messages: tail,
        });
    }
    c.messages.extend(branch.messages);
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

/// Delete a parked branch record permanently (its messages are discarded).
pub fn delete_branch(chat_id: &str, branch_id: &str) -> Option<Chat> {
    let _lock = chat_lock();
    let mut c = get(chat_id)?;
    c.branches.retain(|b| b.id != branch_id);
    c.updated_at = now_ms();
    save(&c);
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::types::{Usage, UsageCost};
    use serde_json::json;

    #[test]
    fn auto_title_cuts_at_a_word() {
        assert_eq!(auto_title("\n  Clean up my Q3 expenses\nmore"), "Clean up my Q3 expenses");
        let long = "Please go through the Q3 expenses export and flag every duplicate charge you find";
        let t = auto_title(long);
        assert!(t.ends_with('…') && t.chars().count() <= 61, "{t}");
        assert!(long.starts_with(t.trim_end_matches('…')));
        assert_eq!(auto_title(&"日本語".repeat(40)).chars().count(), 61);
    }

    fn usage(input: u64, output: u64) -> Usage {
        Usage {
            input,
            output,
            cache_read: 0,
            cache_write: 0,
            cache_write_1h: None,
            reasoning: None,
            total_tokens: input + output,
            cost: UsageCost {
                input: input as f64 * 1.0,
                output: output as f64 * 2.0,
                cache_read: 0.0,
                cache_write: 0.0,
                total: input as f64 * 1.0 + output as f64 * 2.0,
            },
        }
    }

    /// Env-mutating test — must stay single and self-cleaning (see the
    /// convention note in harness_turn tests).
    #[test]
    fn record_usage_merges_deltas_into_totals() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-chatstore-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let chat = create("t", "m", "");
        let msg = append_message(&chat.id, "assistant", serde_json::json!("hi")).unwrap();

        // Two MessageEnds in one run: running totals on the row, deltas in chat.
        record_usage(&chat.id, &msg.id, &usage(100, 10), &usage(100, 10), "anthropic", "claude").unwrap();
        record_usage(&chat.id, &msg.id, &usage(150, 30), &usage(50, 20), "anthropic", "claude").unwrap();

        let c = get(&chat.id).unwrap();
        let row_usage: Usage = serde_json::from_value(c.messages[0].usage.clone().unwrap()).unwrap();
        assert_eq!((row_usage.input, row_usage.output), (150, 30));
        let totals: Usage = serde_json::from_value(c.usage_totals.clone().unwrap()).unwrap();
        assert_eq!((totals.input, totals.output), (150, 30));
        assert_eq!(totals.cost.total, row_usage.cost.total);
        // The row's own spend is the sum of deltas, equal here to the run total.
        let spend = c.messages[0].spend.clone().unwrap();
        assert_eq!((spend.cost, spend.tokens, spend.provider.as_str(), spend.unpriced), (row_usage.cost.total, 180, "anthropic", false));

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Env-mutating test — same convention as above.
    #[test]
    fn fork_truncate_and_restore_are_non_destructive() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-chatstore-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let chat = create("t", "m", "");
        let m1 = append_message(&chat.id, "user", json!("one")).unwrap();
        let m2 = append_message(&chat.id, "assistant", json!("two")).unwrap();
        let m3 = append_message(&chat.id, "user", json!("three")).unwrap();

        // Fork at m2 (inclusive): new chat has 2 messages, source untouched.
        let fork = fork_chat(&chat.id, Some(&m2.id), false).unwrap();
        assert_eq!(fork.messages.len(), 2);
        assert_eq!(fork.parent_chat_id.as_deref(), Some(chat.id.as_str()));
        assert_eq!(get(&chat.id).unwrap().messages.len(), 3);

        // Rewind (truncate) at m1: tail parked, restorable.
        let c = truncate_at_message(&chat.id, &m1.id, None).unwrap();
        assert_eq!(c.messages.len(), 1);
        assert_eq!(c.branches.len(), 1);
        assert_eq!(c.branches[0].messages.len(), 2);

        // Restore: the parked tail returns. Nothing was active after m1, so
        // no new branch is parked.
        let branch_id = c.branches[0].id.clone();
        let c = restore_branch(&chat.id, &branch_id).unwrap();
        assert_eq!(c.messages.len(), 3);
        assert_eq!(c.messages[2].id, m3.id);
        assert!(c.branches.is_empty());

        // Truncate again mid-tail, then restore the NEW parked branch: the
        // replaced tail ("fresh") is parked in its place.
        let c = truncate_at_message(&chat.id, &m1.id, None).unwrap();
        let branch2_id = c.branches[0].id.clone();
        let c = append_message(&chat.id, "assistant", json!("fresh"));
        assert!(c.is_some());
        let c = restore_branch(&chat.id, &branch2_id).unwrap();
        assert_eq!(c.messages.len(), 3);
        assert_eq!(c.messages[1].id, m2.id);
        assert_eq!(c.branches.len(), 1);
        assert_eq!(c.branches[0].messages.len(), 1); // the "fresh" message parked

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Env-mutating test — same convention as above.
    #[test]
    fn edit_rewind_drops_the_message_and_everything_after() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-chatstore-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let chat = create("t", "m", "");
        let u1 = append_message(&chat.id, "user", json!("first")).unwrap();
        let a1 = append_message(&chat.id, "assistant", json!("reply one")).unwrap();
        let u2 = append_message(&chat.id, "user", json!("old question")).unwrap();
        let a2 = append_message(&chat.id, "assistant", json!("old answer")).unwrap();
        append_tool_trace(&chat.id, &a2.id, vec![tool_trace_entry("write_file", &json!({"path": "late.txt"}), true, "ok")]);

        // Editing u2: it and its reply leave the history (and the tool trace
        // that history rebuild would otherwise replay to the model).
        let c = rewind_before_message(&chat.id, &u2.id, None).unwrap();
        assert_eq!(c.messages.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [u1.id.as_str(), a1.id.as_str()]);
        assert!(render_tool_traces(&c.messages).is_none());
        assert_eq!(c.branches.len(), 1);
        assert_eq!(c.branches[0].from_message_id, a1.id);

        // The edited text then runs as a fresh turn: history ends at it + its new reply.
        append_message(&chat.id, "user", json!("new question")).unwrap();
        append_message(&chat.id, "assistant", json!("new answer")).unwrap();
        let texts: Vec<String> = get(&chat.id).unwrap().messages.iter().map(|m| content_to_text(&m.content)).collect();
        assert_eq!(texts, ["first", "reply one", "new question", "new answer"]);

        // Unknown id: found by user ordinal + matching text; mismatched text is refused.
        assert!(rewind_before_message(&chat.id, "client-id", Some((1, "wrong text"))).is_none());
        assert!(rewind_before_message(&chat.id, &a1.id, None).is_none(), "only user messages rewind");
        let c = rewind_before_message(&chat.id, "client-id", Some((0, "first"))).unwrap();
        assert!(c.messages.is_empty());

        // Versions still work: the branch parked from the first message restores.
        let first_branch = c.branches.iter().find(|b| b.from_message_id.is_empty()).unwrap().id.clone();
        let c = restore_branch(&chat.id, &first_branch).unwrap();
        assert_eq!(c.messages.len(), 4);
        assert_eq!(content_to_text(&c.messages[2].content), "new question");

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn trace_entries_keep_capped_calls_and_leave_the_digest_block() {
        let big = "x".repeat(TRACE_OUTPUT_CAP + 50);
        let e = tool_trace_entry("read", &json!({ "path": "a.txt" }), true, &big);
        assert_eq!(e["input"], json!({ "path": "a.txt" }));
        let out = e["output"].as_str().unwrap();
        assert!(out.starts_with(&big[..TRACE_OUTPUT_CAP]) && out.ends_with("for the rest]") && out.len() < big.len() + 60);
        let huge = tool_trace_entry("write", &json!({ "content": "y".repeat(TRACE_INPUT_CAP) }), true, "ok");
        assert!(huge["input"]["clipped"].as_str().unwrap().ends_with("for the rest]"));
        let mut m = ChatMessage { id: "a".into(), role: "assistant".into(), content: json!("x"), created_at: 0, activities: vec![], tool_trace: vec![e], usage: None, spend: None, speaker: String::new() };
        assert!(render_tool_traces(std::slice::from_ref(&m)).is_none(), "full calls are replayed, not digested");
        m.tool_trace.push(json!({ "name": "bash", "args": "{}", "ok": true, "digest": "old" }));
        assert!(render_tool_traces(&[m]).unwrap().contains("old"));
    }

    /// Env-mutating test — must stay single and self-cleaning.
    #[test]
    fn saved_compaction_survives_until_a_covered_row_changes() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-chatstore-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let chat = create("t", "m", "");
        let ids: Vec<String> = ["a", "b", "c", "d", "e", "f"]
            .iter()
            .enumerate()
            .map(|(i, t)| append_message(&chat.id, if i % 2 == 0 { "user" } else { "assistant" }, json!(t)).unwrap().id)
            .collect();
        set_compaction(&chat.id, "sum", 99);
        assert!(get(&chat.id).unwrap().compacted_summary.is_empty(), "a cursor past the rows is refused");
        set_compaction(&chat.id, "sum", 4);
        let saved = |id: &str| { let c = get(id).unwrap(); (c.compacted_summary, c.compaction_cursor) };
        assert_eq!(saved(&chat.id), ("sum".into(), 4));

        // Rows after the cursor can change freely.
        update_message(&chat.id, &ids[5], Some(json!("F")), None);
        truncate_at_message(&chat.id, &ids[4], None);
        assert_eq!(saved(&chat.id), ("sum".into(), 4));
        // A fork that keeps every covered row keeps the summary; one that doesn't drops it.
        assert_eq!(fork_chat(&chat.id, Some(&ids[3]), false).unwrap().compaction_cursor, 4);
        assert!(fork_chat(&chat.id, Some(&ids[2]), false).unwrap().compacted_summary.is_empty());
        // Editing a covered row makes the summary stale.
        update_message(&chat.id, &ids[1], Some(json!("B")), None);
        assert_eq!(saved(&chat.id), (String::new(), 0));

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Env-mutating test — must stay single and self-cleaning.
    #[test]
    fn search_finds_past_chats_by_every_word() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-chatstore-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let old = create("Q3 budget", "m", "");
        append_message(&old.id, "user", serde_json::json!("Can you check the Q3 budget for the Lisbon trip?")).unwrap();
        append_message(&old.id, "assistant", serde_json::json!("The Lisbon trip comes to €2,400, under budget.")).unwrap();
        let other = create("Recipes", "m", "");
        append_message(&other.id, "user", serde_json::json!("Dinner ideas with lisbon-style sardines")).unwrap();
        let current = create("Now", "m", "");
        append_message(&current.id, "user", serde_json::json!("what did we say about the Lisbon budget?")).unwrap();

        let hits = search("lisbon BUDGET", &current.id, 5);
        assert_eq!(hits.len(), 1, "every word must match, and the current chat is skipped");
        assert_eq!(hits[0].id, old.id);
        assert!(hits[0].excerpts.iter().any(|e| e.starts_with("Assistant: ") && e.contains("€2,400")));
        assert_eq!(search("sardines", &current.id, 5)[0].id, other.id);
        assert!(search("   ", &current.id, 5).is_empty());

        let text = transcript(&old.id).unwrap();
        assert!(text.starts_with("# Q3 budget") && text.contains("User: Can you check"));
        assert!(transcript("../secrets").is_none());

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }
    /// A fresh ZWORK_HOME for one test (the caller holds HOME_ENV_LOCK).
    fn temp_home() -> (Option<String>, PathBuf) {
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-lock-{}", Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);
        (prev, home)
    }

    fn restore_home(prev: Option<String>, home: PathBuf) {
        match prev {
            Some(p) => std::env::set_var("ZWORK_HOME", p),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = fs::remove_dir_all(home);
    }

    /// A chat big enough that a read-modify-write takes a moment, with a reply being streamed.
    fn big_chat_with_live_row() -> (String, String) {
        let chat = create("t", "m", "");
        for i in 0..40 {
            append_message(&chat.id, "user", json!(format!("q{i} ").repeat(500)));
        }
        let live = append_message(&chat.id, "assistant", json!("")).unwrap();
        (chat.id, live.id)
    }

    #[test]
    fn a_rename_during_streaming_saves_is_not_overwritten() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (prev, home) = temp_home();
        let (id, live) = big_chat_with_live_row();

        let saver = std::thread::spawn({
            let (id, live) = (id.clone(), live.clone());
            move || {
                for n in 0..400 {
                    update_message(&id, &live, Some(json!(format!("text {n}"))), None);
                }
            }
        });
        // Each rename must still be there once it has returned: no save that
        // read the chat before it may land after it.
        for n in 0..400 {
            rename(&id, &format!("title {n}"));
            let seen = get(&id).unwrap().title;
            assert_eq!(seen, format!("title {n}"), "a streaming save overwrote the rename");
        }
        saver.join().unwrap();
        assert_eq!(get(&id).unwrap().title, "title 399");
        restore_home(prev, home);
    }

    #[test]
    fn a_card_answer_lands_while_a_reply_streams() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (prev, home) = temp_home();
        let (id, live) = big_chat_with_live_row();
        let card = crate::cards::build(&json!({ "kind": "settings", "page": "models" }), &[]).unwrap();
        let card_id = card["id"].as_str().unwrap().to_string();
        let earlier = append_message(&id, "assistant", json!("Open Settings.")).unwrap();
        update_message(&id, &earlier.id, None, Some(vec![json!({ "id": "a1", "label": "Card", "done": true, "tool": "show_card", "card": card })]));

        let saver = std::thread::spawn({
            let (id, live) = (id.clone(), live.clone());
            move || {
                for n in 0..400 {
                    update_message(&id, &live, Some(json!(format!("text {n}"))), None);
                }
            }
        });
        crate::cards::set_answer(&id, &card_id, "opened").unwrap();
        saver.join().unwrap();

        let chat = get(&id).unwrap();
        let saved = chat.messages.iter().find(|m| m.id == earlier.id).unwrap();
        assert_eq!(saved.activities[0]["card"]["answer"], "opened", "the answer was lost");
        let row = chat.messages.iter().find(|m| m.id == live).unwrap();
        assert_eq!(row.content, json!("text 399"), "the last streamed text was lost");
        restore_home(prev, home);
    }

    #[test]
    fn a_generated_title_only_replaces_the_untouched_one() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (prev, home) = temp_home();
        let chat = create("New chat", "m", "");
        append_message(&chat.id, "user", json!("Plan my week"));
        let auto = get(&chat.id).unwrap().title;
        assert_eq!(auto, auto_title("Plan my week"));

        // The user renamed it while the title was being written: theirs stays.
        rename(&chat.id, "My own name");
        assert!(rename_if_title(&chat.id, &auto, "Weekly planning").is_none());
        assert_eq!(get(&chat.id).unwrap().title, "My own name");

        // Untouched: the generated title replaces it.
        let other = create("New chat", "m", "");
        append_message(&other.id, "user", json!("Plan my week"));
        assert_eq!(rename_if_title(&other.id, &auto, "Weekly planning").unwrap().title, "Weekly planning");
        assert_eq!(get(&other.id).unwrap().title, "Weekly planning");
        restore_home(prev, home);
    }

    #[test]
    fn a_delete_during_saves_is_not_undone_by_a_save() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (prev, home) = temp_home();
        for _ in 0..20 {
            let (id, live) = big_chat_with_live_row();
            let saver = std::thread::spawn({
                let (id, live) = (id.clone(), live.clone());
                move || {
                    for n in 0..60 {
                        update_message(&id, &live, Some(json!(format!("text {n}"))), None);
                    }
                }
            });
            std::thread::sleep(std::time::Duration::from_millis(2));
            assert!(delete(&id));
            saver.join().unwrap();
            assert!(get(&id).is_none(), "a save brought the deleted chat back");
        }
        restore_home(prev, home);
    }

    /// Env-mutating test — same convention as above.
    #[test]
    fn group_rows_carry_the_speaker_they_were_given_and_old_chats_stay_plain() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-chatstore-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        // A chat file from before group chats: no crew_ids, no speaker. It loads, and replies stay unlabelled.
        let old = create("old", "m", "");
        let path = chats_dir().join(format!("{}.json", old.id));
        let mut raw: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        raw.as_object_mut().unwrap().remove("crew_ids");
        std::fs::write(&path, raw.to_string()).unwrap();
        let reply = append_message(&old.id, "assistant", serde_json::json!("hi")).unwrap();
        assert!(reply.speaker.is_empty());
        assert!(get(&old.id).unwrap().crew_ids.is_empty());

        // In a group, the row takes the speaker passed in, not whoever the chat last pointed at.
        let mut group = create("g", "m", "");
        group.crew_ids = vec!["a".into(), "b".into()];
        group.crew_id = "a".into();
        save(&group);
        assert_eq!(append_message_as(&group.id, "assistant", serde_json::json!("x"), Some("b")).unwrap().speaker, "b");
        assert_eq!(append_message(&group.id, "assistant", serde_json::json!("y")).unwrap().speaker, "a");
        assert!(append_message(&group.id, "user", serde_json::json!("z")).unwrap().speaker.is_empty());

        restore_home(prev, home);
    }

    #[test]
    fn a_group_summary_shows_who_spoke_last_and_skips_system_lines() {
        let rows = vec![
            serde_json::json!({"role": "user", "content": "hi"}),
            serde_json::json!({"role": "assistant", "speaker": "max", "content": "hey there"}),
            serde_json::json!({"role": "system", "content": "Sam joined"}),
        ];
        assert_eq!(last_say(&rows), ("max".to_string(), "hey there".to_string()));
        assert_eq!(last_say(&rows[..1]), (String::new(), "hi".to_string()));
        assert_eq!(last_say(&[]), (String::new(), String::new()));
        // Someone in a shared group: their name, never "You".
        let kim = vec![serde_json::json!({"role": "user", "speaker": "room:Kim", "content": "sure, connecting git"})];
        assert_eq!(last_say(&kim), ("room:Kim".to_string(), "sure, connecting git".to_string()));
    }
}
