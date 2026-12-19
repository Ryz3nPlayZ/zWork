//! Motes: zWork's take on ChatGPT's "Dots" — a small, always-on personal
//! helper that lives in the sidebar with its own name, look, standing focus,
//! activity feed and conversation.
//!
//! The primary mote is created automatically the first time the app asks for
//! it. Everything is stored in `motes.json` in zWork's home folder.

use std::path::PathBuf;

use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_ACTIVITY: usize = 14;

const LOOK_IDS: &[(&str, &str)] = &[
    ("aurora", "Aurora"),
    ("ember", "Ember"),
    ("moss", "Moss"),
    ("tide", "Tide"),
    ("dusk", "Dusk"),
    ("rose", "Rose"),
    ("gold", "Gold"),
];

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

fn store_path() -> PathBuf {
    crate::paths::home_dir().join("motes.json")
}

fn clean_name(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned: String = collapsed.chars().filter(|c| !c.is_control()).take(32).collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "Mote".to_string()
    } else {
        cleaned
    }
}

fn clean_look(raw: &str) -> String {
    let key = raw.trim().to_ascii_lowercase();
    if LOOK_IDS.iter().any(|(id, _)| *id == key) {
        key
    } else {
        "aurora".to_string()
    }
}

fn snippet(raw: &str, max: usize) -> String {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        text
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}

fn looks() -> Value {
    Value::Array(
        LOOK_IDS
            .iter()
            .map(|(id, label)| json!({ "id": id, "label": label }))
            .collect(),
    )
}

fn default_mote() -> Value {
    let now = now_ms();
    json!({
        "id": new_id("mote"),
        "name": "Mote",
        "look": "aurora",
        "instructions": "",
        "paused": false,
        "chat_id": "",
        "created_at": now,
        "updated_at": now,
        "activity": [
            {
                "id": new_id("act"),
                "title": "Ready when you are",
                "detail": "Give me a focus, or send a message to put me to work.",
                "status": "idle",
                "created_at": now
            }
        ]
    })
}

fn load_raw() -> Vec<Value> {
    let path = store_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    doc.get("motes")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter(|m| m.get("id").and_then(Value::as_str).is_some_and(|id| !id.is_empty()))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn save_all(motes: &[Value]) {
    let path = store_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let doc = json!({ "motes": motes });
    if let Ok(text) = serde_json::to_string_pretty(&doc) {
        let _ = std::fs::write(&path, text);
    }
}

/// Loads every mote, creating the default primary mote on first run.
pub fn ensure() -> Vec<Value> {
    let mut list = load_raw();
    if list.is_empty() {
        list.push(default_mote());
        save_all(&list);
    }
    list
}

fn push_activity(mote: &mut Value, title: &str, detail: &str, status: &str, at: i64) {
    let Some(list) = mote.get_mut("activity").and_then(Value::as_array_mut) else {
        if let Some(obj) = mote.as_object_mut() {
            obj.insert("activity".into(), Value::Array(Vec::new()));
        }
        if let Some(list) = mote.get_mut("activity").and_then(Value::as_array_mut) {
            list.insert(
                0,
                json!({ "id": new_id("act"), "title": title, "detail": detail, "status": status, "created_at": at }),
            );
            list.truncate(MAX_ACTIVITY);
        }
        return;
    };
    list.insert(
        0,
        json!({ "id": new_id("act"), "title": title, "detail": detail, "status": status, "created_at": at }),
    );
    list.truncate(MAX_ACTIVITY);
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

pub async fn list_handler() -> impl IntoResponse {
    Json(json!({ "motes": ensure(), "looks": looks() }))
}

#[derive(Deserialize)]
pub struct SaveMoteBody {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub look: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
}

pub async fn save_handler(Json(body): Json<SaveMoteBody>) -> impl IntoResponse {
    let mut list = ensure();
    let now = now_ms();
    let wanted = body.id.unwrap_or_default().trim().to_string();
    let idx = list
        .iter()
        .position(|m| m.get("id").and_then(Value::as_str) == Some(wanted.as_str()))
        .unwrap_or_else(|| {
            list.insert(0, default_mote());
            0
        });
    let mote = &mut list[idx];
    if let Some(name) = body.name {
        mote["name"] = json!(clean_name(&name));
    }
    if let Some(look) = body.look {
        let look = clean_look(&look);
        if mote.get("look").and_then(Value::as_str) != Some(look.as_str()) {
            mote["look"] = json!(look);
            mote["updated_at"] = json!(now);
        }
    }
    if let Some(instr) = body.instructions {
        let cleaned: String = instr.trim().chars().take(600).collect();
        let changed = mote.get("instructions").and_then(Value::as_str).unwrap_or("") != cleaned;
        if changed {
            mote["instructions"] = json!(cleaned);
            mote["updated_at"] = json!(now);
            if !cleaned.is_empty() {
                let detail = snippet(&cleaned, 110);
                push_activity(mote, "Updated my focus", &detail, "done", now);
            }
        }
    }
    save_all(&list);
    Json(json!({ "motes": list, "looks": looks() }))
}

#[derive(Deserialize)]
pub struct MoteIdBody {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub paused: Option<bool>,
}

pub async fn pause_handler(Json(body): Json<MoteIdBody>) -> impl IntoResponse {
    let mut list = ensure();
    let now = now_ms();
    if let Some(mote) = list
        .iter_mut()
        .find(|m| m.get("id").and_then(Value::as_str) == Some(body.id.as_str()))
    {
        let was_paused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
        let paused = body.paused.unwrap_or(!was_paused);
        if paused != was_paused {
            mote["paused"] = json!(paused);
            mote["updated_at"] = json!(now);
            if paused {
                push_activity(mote, "Paused", "Holding off until you turn me back on.", "idle", now);
            } else {
                push_activity(mote, "Back on", "Ready to pick things back up.", "done", now);
            }
        }
    }
    save_all(&list);
    Json(json!({ "motes": list, "looks": looks() }))
}

pub async fn delete_handler(Json(body): Json<MoteIdBody>) -> impl IntoResponse {
    let mut list = ensure();
    list.retain(|m| m.get("id").and_then(Value::as_str) != Some(body.id.as_str()));
    if list.is_empty() {
        list.push(default_mote());
    }
    save_all(&list);
    Json(json!({ "motes": list, "looks": looks() }))
}

// ---------------------------------------------------------------------------
// Chat integration
// ---------------------------------------------------------------------------

/// System-context note that gives a chat the voice and standing focus of the
/// mote it belongs to.
pub fn persona_note(id: &str) -> Option<String> {
    if id.trim().is_empty() {
        return None;
    }
    let list = load_raw();
    let mote = list
        .iter()
        .find(|m| m.get("id").and_then(Value::as_str) == Some(id))?;
    let name = mote.get("name").and_then(Value::as_str).unwrap_or("Mote").trim().to_string();
    let focus = mote.get("instructions").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let mut out = format!(
        "## Your mote\nYou are {name}, the user's personal mote in zWork — a warm, capable, always-on helper. \
         Speak as {name} in the first person (don't mention being a language model or the mote implementation). \
         Keep replies practical, concise and proactive: suggest or take the next helpful step, and say what needs \
         the user's judgment."
    );
    if !focus.is_empty() {
        out.push_str("\n\nStanding focus from the user:\n");
        out.push_str(&focus);
    }
    out.push_str(
        "\n\nEmoji reactions: when a full reply isn't needed — the user just said thanks, ok, lol, \
         congrats, good night, or similar — reply with ONLY a single emoji and nothing else \
         (for example 👍, ❤️, 😂, 🎉, 🔥, 🙏, ✅). zWork shows a lone emoji as a reaction on the \
         user's message instead of a full chat bubble. Never add words, punctuation or a second emoji to a reaction. \
         Otherwise, reply normally.",
    );
    Some(out)
}

/// Links a chat to its mote and records the exchange in the mote's activity.
pub fn note_message(mote_id: &str, chat_id: &str, message: &str) {
    if mote_id.trim().is_empty() || chat_id.trim().is_empty() {
        return;
    }
    let mut list = ensure();
    let now = now_ms();
    if let Some(mote) = list
        .iter_mut()
        .find(|m| m.get("id").and_then(Value::as_str) == Some(mote_id))
    {
        let is_new_chat = mote.get("chat_id").and_then(Value::as_str) != Some(chat_id);
        mote["chat_id"] = json!(chat_id);
        mote["updated_at"] = json!(now);
        let detail = snippet(message, 110);
        if detail.is_empty() {
            // Nothing worth recording.
        } else if is_new_chat {
            push_activity(mote, "Started a chat", &detail, "working", now);
        } else {
            push_activity(mote, "Chatting with you", &detail, "done", now);
        }
        save_all(&list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            match self.0.take() {
                Some(v) => std::env::set_var("ZWORK_HOME", v),
                None => std::env::remove_var("ZWORK_HOME"),
            }
        }
    }

    #[test]
    fn ensure_creates_a_primary_mote_and_links_chats() {
        let _guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let restore = Restore(std::env::var("ZWORK_HOME").ok());
        let home = std::env::temp_dir().join(format!("zwork-motes-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("ZWORK_HOME", &home);

        let motes = ensure();
        assert_eq!(motes.len(), 1);
        let id = motes[0]["id"].as_str().unwrap().to_string();
        assert_eq!(motes[0]["name"], "Mote");
        assert!(persona_note(&id).unwrap().contains("You are Mote"));

        note_message(&id, "chat-1", "Help me plan the week");
        let after = ensure();
        assert_eq!(after[0]["chat_id"], "chat-1");
        let acts = after[0]["activity"].as_array().unwrap();
        assert_eq!(acts[0]["title"], "Started a chat");
        assert_eq!(acts[0]["detail"], "Help me plan the week");

        drop(restore);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn saves_look_and_focus_without_losing_state() {
        let _guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let restore = Restore(std::env::var("ZWORK_HOME").ok());
        let home = std::env::temp_dir().join(format!("zwork-motes-save-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("ZWORK_HOME", &home);

        let id = ensure()[0]["id"].as_str().unwrap().to_string();
        let mut list = ensure();
        let mote = list.iter_mut().find(|m| m["id"] == id).unwrap();
        mote["name"] = json!(clean_name("  Nova   Q  "));
        mote["look"] = json!(clean_look("EMBER"));
        mote["instructions"] = json!("Keep tabs on my inbox and draft replies when asked.");
        save_all(&list);
        let reloaded = ensure();
        assert_eq!(reloaded[0]["name"], "Nova Q");
        assert_eq!(reloaded[0]["look"], "ember");
        assert!(persona_note(&id).unwrap().contains("Keep tabs on my inbox"));

        drop(restore);
        let _ = std::fs::remove_dir_all(&home);
    }
}
