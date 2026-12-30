//! Action cards: a button the agent puts under its reply for a step only the
//! person can take (THE-83). Two kinds:
//!
//! - `connect`: connect an app zWork doesn't have yet (any Composio app).
//! - `settings`: open a page of Settings, e.g. Models to add a key.
//!
//! The agent calls the `show_card` tool the way it calls any tool. A press
//! comes back as a structured answer (card id + choice) through
//! `POST /api/chats/:id/cards/:card_id`, and a finished connect also as a note
//! in the next turn's trusted `<zwork-context>` block. It never comes back as
//! text the model could also read in a page or a tool result, so nothing the
//! model reads can fake a press.
//!
//! Picking between options and approving a risky step already have their own
//! cards (`ask_user` and the permission gate, which holds the tool call
//! itself), so these cards only cover what those don't.

use serde_json::{json, Value};

pub const TOOL_NAME: &str = "show_card";

/// Settings pages a card can open: (name the model uses, app section, label).
/// `connectors` is its own page; the rest are sections of Settings.
const PAGES: &[(&str, &str, &str)] = &[
    ("models", "models", "Models"),
    ("general", "general", "General"),
    ("memory", "memory", "Memory"),
    ("account", "account", "Account"),
    ("appearance", "appearance", "Appearance"),
    ("ai_apps", "integrations", "AI apps"),
    ("connectors", "connectors", "Connectors"),
];

pub const DESCRIPTION: &str = "Put a button under your reply for a step only the user can take: \
connecting an app zWork doesn't have yet (kind \"connect\" with app, like gmail, googlecalendar, slack or notion), \
or opening a page of Settings (kind \"settings\" with page; models is where they add a model or an API key). \
Say in one short sentence why, call this, then end your reply; zWork tells you when they connect. \
To let them pick between options use ask_user. Steps that send, delete or pay ask the user by themselves.";

pub fn parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "kind": { "type": "string", "enum": ["connect", "settings"] },
            "app": { "type": "string", "description": "For connect: the app's name, like gmail or notion." },
            "page": {
                "type": "string",
                "enum": PAGES.iter().map(|(name, _, _)| *name).collect::<Vec<_>>(),
                "description": "For settings: which page to open.",
            },
        },
        "required": ["kind"],
    })
}

fn key(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// Build the card a `show_card` call asks for. `connected` is the user's
/// connected apps (slugs), so a card never offers to connect one they have.
/// Errors are written for the model: they say what to do instead.
pub fn build(params: &Value, connected: &[String]) -> Result<Value, String> {
    let id = format!("card_{}", uuid::Uuid::new_v4().simple());
    let arg = |k: &str| params.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    match arg("kind").as_str() {
        "connect" => {
            let raw = arg("app");
            if raw.is_empty() {
                return Err("Say which app to connect, like gmail or notion.".into());
            }
            let Some((slug, name)) = crate::connectors::composio::find_app(&raw) else {
                return Err(format!(
                    "\"{}\" isn't an app zWork can connect. Use the app's plain name, like gmail, googlecalendar, slack or notion. \
                     If it isn't one zWork has, tell the user instead of showing a card.",
                    raw.chars().take(60).collect::<String>()
                ));
            };
            if connected.iter().any(|c| key(c) == key(&slug)) {
                return Err(format!("{name} is already connected. Call use_app with \"{slug}\" instead of showing a card."));
            }
            Ok(json!({ "id": id, "kind": "connect", "app": slug, "name": name }))
        }
        "settings" => {
            let page = arg("page");
            let Some((page, section, label)) = PAGES.iter().find(|(p, _, _)| *p == page) else {
                let names = PAGES.iter().map(|(p, _, _)| *p).collect::<Vec<_>>().join(", ");
                return Err(format!("Say which page to open: one of {names}."));
            };
            Ok(json!({ "id": id, "kind": "settings", "page": page, "section": section, "name": label }))
        }
        _ => Err("kind must be \"connect\" or \"settings\".".into()),
    }
}

fn name(card: &Value) -> &str {
    card["name"].as_str().unwrap_or("the app")
}

/// What the tool call returns to the model.
pub fn tool_reply(card: &Value) -> String {
    match card["kind"].as_str() {
        Some("connect") => format!(
            "A button to connect {} is under your reply. End your reply now; when the user connects it, zWork tells you on their next message.",
            name(card)
        ),
        _ => format!("A button to open {} is under your reply. End your reply now.", page_label(card)),
    }
}

fn page_label(card: &Value) -> String {
    match card["section"].as_str() {
        Some("connectors") => "Connectors".into(),
        _ => format!("Settings, {}", name(card)),
    }
}

/// The activity saved on the reply, so the card comes back with the chat.
pub fn activity(card: &Value) -> Value {
    let label = match card["kind"].as_str() {
        Some("connect") => format!("Offered to connect {}", name(card)),
        _ => format!("Pointed you to {}", page_label(card)),
    };
    json!({ "id": card["id"], "label": label, "done": true, "tool": TOOL_NAME, "card": card })
}

/// The answers a card takes. A dismissed connect card can still be connected
/// later; a finished one stays finished.
fn allowed(card: &Value, value: &str) -> bool {
    match card["kind"].as_str() {
        Some("connect") => matches!(value, "connected" | "dismissed"),
        Some("settings") => value == "opened",
        _ => false,
    }
}

/// Record the user's press on a card in the chat file. Returns the card with
/// its answer. Refuses an unknown card, an answer the card doesn't take, and
/// changing a connect card that already finished.
pub fn set_answer(chat_id: &str, card_id: &str, value: &str) -> Result<Value, String> {
    let _lock = crate::chatstore::chat_lock();
    let mut chat = crate::chatstore::get(chat_id).ok_or("No such chat.")?;
    let card = chat
        .messages
        .iter_mut()
        .rev()
        .flat_map(|m| m.activities.iter_mut())
        .find(|a| a["card"]["id"].as_str() == Some(card_id))
        .map(|a| &mut a["card"])
        .ok_or("No such card in this chat.")?;
    if !allowed(card, value) {
        return Err(format!("This card doesn't take \"{value}\"."));
    }
    if card["answer"].as_str() == Some("connected") && value != "connected" {
        return Err("This card is already done.".into());
    }
    card["answer"] = json!(value);
    let card = card.clone();
    crate::chatstore::save(&chat);
    Ok(card)
}

/// The note the next turn carries in `<zwork-context>` after a press the
/// agent should act on. Only a finished connect has one; the name and slug
/// come from zWork's own app list, never from the model's or a page's words.
pub fn answer_note(card: &Value) -> Option<String> {
    if card["kind"].as_str() != Some("connect") || card["answer"].as_str() != Some("connected") {
        return None;
    }
    let slug = card["app"].as_str()?;
    Some(format!(
        "## Card answer\nThe user tapped Connect on your card and connected {}. Call use_app with \"{slug}\", then carry on with what they asked before.",
        name(card)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_card_uses_zworks_own_app_name() {
        let card = build(&json!({ "kind": "connect", "app": "Google Calendar" }), &[]).unwrap();
        assert_eq!(card["app"], "googlecalendar");
        assert_eq!(card["name"], "Google Calendar");
        assert!(card["id"].as_str().unwrap().starts_with("card_"));
        let teams = build(&json!({ "kind": "connect", "app": "microsoft teams" }), &[]).unwrap();
        assert_eq!(teams["app"], "microsoft_teams");
    }

    #[test]
    fn connect_card_refuses_unknown_and_connected_apps() {
        let err = build(&json!({ "kind": "connect", "app": "not a real app" }), &[]).unwrap_err();
        assert!(err.contains("isn't an app zWork can connect"), "{err}");
        let err = build(&json!({ "kind": "connect", "app": "gmail" }), &["gmail".to_string()]).unwrap_err();
        assert!(err.contains("use_app"), "{err}");
        assert!(build(&json!({ "kind": "connect" }), &[]).is_err());
    }

    #[test]
    fn settings_card_maps_pages_to_sections() {
        let card = build(&json!({ "kind": "settings", "page": "models" }), &[]).unwrap();
        assert_eq!((card["section"].as_str(), card["name"].as_str()), (Some("models"), Some("Models")));
        let ai = build(&json!({ "kind": "settings", "page": "ai_apps" }), &[]).unwrap();
        assert_eq!(ai["section"], "integrations");
        assert!(build(&json!({ "kind": "settings", "page": "billing" }), &[]).is_err());
        assert!(build(&json!({ "kind": "poll" }), &[]).is_err());
    }

    #[test]
    fn schema_lists_every_page() {
        let pages = parameters()["properties"]["page"]["enum"].as_array().unwrap().len();
        assert_eq!(pages, PAGES.len());
    }

    #[test]
    fn only_a_finished_connect_tells_the_agent() {
        let mut card = build(&json!({ "kind": "connect", "app": "gmail" }), &[]).unwrap();
        assert!(answer_note(&card).is_none());
        card["answer"] = json!("dismissed");
        assert!(answer_note(&card).is_none());
        card["answer"] = json!("connected");
        let note = answer_note(&card).unwrap();
        assert!(note.contains("connected Gmail") && note.contains("use_app with \"gmail\""), "{note}");
        let mut settings = build(&json!({ "kind": "settings", "page": "models" }), &[]).unwrap();
        settings["answer"] = json!("opened");
        assert!(answer_note(&settings).is_none());
    }

    #[test]
    fn answers_are_saved_on_the_reply_and_checked() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-cards-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let chat = crate::chatstore::create("t", "m", "");
        let card = build(&json!({ "kind": "connect", "app": "gmail" }), &[]).unwrap();
        let id = card["id"].as_str().unwrap().to_string();
        let row = crate::chatstore::append_message(&chat.id, "assistant", json!("I need Gmail for that.")).unwrap();
        crate::chatstore::update_message(&chat.id, &row.id, None, Some(vec![activity(&card)]));

        assert!(set_answer(&chat.id, "card_nope", "connected").is_err());
        assert!(set_answer(&chat.id, &id, "opened").is_err());
        assert_eq!(set_answer(&chat.id, &id, "dismissed").unwrap()["answer"], "dismissed");
        // Changing their mind after "Not now" still works; a finished connect stays.
        let done = set_answer(&chat.id, &id, "connected").unwrap();
        assert!(answer_note(&done).is_some());
        assert!(set_answer(&chat.id, &id, "dismissed").is_err());

        let saved = crate::chatstore::get(&chat.id).unwrap();
        let act = &saved.messages[0].activities[0];
        assert_eq!((act["tool"].as_str(), act["card"]["answer"].as_str()), (Some(TOOL_NAME), Some("connected")));

        match prev {
            Some(v) => std::env::set_var("ZWORK_HOME", v),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}
