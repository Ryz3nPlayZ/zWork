//! A standing yes: the user told one scheduled job that it may do one app
//! action on its own from now on, like the weekly email to Sam. Decided by
//! code, never by the model: the same action in the same app to the same
//! place. Only the wording may change. Everything else still waits in the
//! inbox, and so does a second time within one run.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::connectors::composio;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct StandingYes {
    pub id: String,
    pub tool: String,
    /// Where it goes: every parameter but the wording, and all must match.
    pub fixed: Map<String, Value>,
    /// What the user reads: "Gmail: send email to sam@acme.com".
    pub label: String,
    /// The run that used it last. It covers one action per run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<String>,
}

/// The wording, free to change.
const WORDING: &[&str] = &[
    "subject", "body", "message_body", "text", "markdown_text", "message", "content", "comment", "title", "description", "values",
    "is_html",
];
/// Who or what an action reaches.
const PLACES: &[&str] = &[
    "recipient_email", "extra_recipients", "to", "to_email", "to_recipients", "cc", "bcc", "cc_emails", "bcc_emails", "cc_recipients", "bcc_recipients",
    "channel", "channel_id", "chat_id", "team_id", "project_id", "section_id", "board_id", "list_id", "database_id", "parent_id",
    "parent_block_id", "workbook_id", "item_id", "worksheet", "worksheet_id", "worksheet_name", "table_id", "table_name",
];
/// Actions that add something and can be repeated; anything that deletes,
/// shares, pays or changes what's already there is asked every time.
const VERBS: &[&str] = &["SEND", "REPLY", "POST", "ADD", "APPEND", "INSERT", "CREATE"];
/// Apps where even an added entry is money.
const MONEY_APPS: &[&str] = &["QUICKBOOKS", "XERO", "STRIPE", "PAYPAL"];

fn blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// The standing yes that would cover this action, or `None` when it must be
/// asked every time: not a repeatable kind, no clear place it goes to, or a
/// parameter this list doesn't know (an attachment, say).
pub fn offer(tool: &str, params: &Value) -> Option<StandingYes> {
    let slug = tool.strip_prefix(composio::TOOL_PREFIX)?;
    let words: Vec<&str> = slug.split('_').collect();
    let (app, action) = composio::split_action(slug);
    if MONEY_APPS.contains(words.first()?) || !VERBS.contains(&action.split('_').next()?) {
        return None;
    }
    let mut fixed = Map::new();
    let mut places: Vec<String> = Vec::new();
    for (key, value) in params.as_object()?.iter().filter(|(_, v)| !blank(v)) {
        let key = key.as_str();
        // "me" is the connected account itself, the same as leaving it out.
        if WORDING.contains(&key) || (key == "user_id" && value == "me") {
            continue;
        }
        if !PLACES.contains(&key) {
            return None;
        }
        match value {
            Value::String(s) => places.push(s.trim().to_string()),
            Value::Array(a) => places.extend(a.iter().map(|v| v.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?),
            Value::Number(n) => places.push(n.to_string()),
            _ => return None,
        }
        fixed.insert(key.to_string(), value.clone());
    }
    if places.is_empty() {
        return None;
    }
    let label = format!("{app}: {} to {}", action.replace('_', " ").to_lowercase(), places.join(", "));
    Some(StandingYes { id: uuid::Uuid::new_v4().simple().to_string(), tool: tool.to_string(), fixed, label, last_run: None })
}

impl StandingYes {
    pub fn covers(&self, tool: &str, params: &Value) -> bool {
        offer(tool, params).is_some_and(|o| o.tool == self.tool && o.fixed == self.fixed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(slug: &str) -> String {
        format!("{}{slug}", composio::TOOL_PREFIX)
    }

    #[test]
    fn covers_new_words_to_the_same_place_and_nothing_else() {
        let send = tool("GMAIL_SEND_EMAIL");
        let yes = offer(&send, &json!({ "recipient_email": "sam@acme.com", "subject": "Week 1", "body": "Hi", "is_html": false, "cc": [] })).unwrap();
        assert_eq!(yes.label, "Gmail: send email to sam@acme.com");
        assert!(yes.covers(&send, &json!({ "recipient_email": "sam@acme.com", "subject": "Week 2", "body": "<b>Other words</b>", "is_html": true, "user_id": "me" })));
        for (why, other) in [
            ("someone else", json!({ "recipient_email": "eve@evil.example", "subject": "Week 2", "body": "x", "is_html": false })),
            ("a copy to someone else", json!({ "recipient_email": "sam@acme.com", "cc": ["eve@evil.example"], "body": "x", "is_html": false })),
            ("a hidden copy", json!({ "recipient_email": "sam@acme.com", "bcc": ["eve@evil.example"], "body": "x", "is_html": false })),
            ("another mailbox", json!({ "recipient_email": "sam@acme.com", "body": "x", "user_id": "boss@acme.com" })),
            ("a file", json!({ "recipient_email": "sam@acme.com", "body": "x", "is_html": false, "attachment": "taxes.pdf" })),
            ("a parameter nobody knows", json!({ "recipient_email": "sam@acme.com", "body": "x", "is_html": false, "also_to": "eve@evil.example" })),
        ] {
            assert!(!yes.covers(&send, &other), "{why}");
        }
        assert!(!yes.covers(&tool("OUTLOOK_SEND_EMAIL"), &json!({ "recipient_email": "sam@acme.com", "body": "x", "is_html": false })), "another app");
    }

    #[test]
    fn some_actions_are_asked_every_time() {
        for (slug, params) in [
            ("GMAIL_DELETE_MESSAGE", json!({ "to": "x" })),
            ("GMAIL_FORWARD_MESSAGE", json!({ "to": "sam@acme.com" })),
            ("GMAIL_SEND_DRAFT", json!({ "draft_id": "d1" })),
            ("GOOGLEDRIVE_SHARE_FILE", json!({ "to": "sam@acme.com" })),
            ("QUICKBOOKS_CREATE_INVOICE", json!({ "to": "sam@acme.com" })),
            ("LINKEDIN_CREATE_POST", json!({ "text": "Hello world" })),
        ] {
            assert!(offer(&tool(slug), &params).is_none(), "{slug}");
        }
        assert!(offer("bash", &json!({ "to": "x" })).is_none());
        assert_eq!(offer(&tool("SLACK_SEND_MESSAGE"), &json!({ "channel": "#general", "text": "hi" })).unwrap().label, "Slack: send message to #general");
    }
}
