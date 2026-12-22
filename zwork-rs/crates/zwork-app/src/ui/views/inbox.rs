//! What you can do with an Inbox message (InboxPage.tsx `Message`).

use std::cell::RefCell;
use std::collections::HashSet;

use gpui_kit::*;
use serde_json::{json, Value};

use super::{hover_reset, inbox_delete_controls};
use crate::app::{AppEvent, Root};
use crate::model::s;
use crate::ui::widgets::{self, BtnKind};

const OK_PREFIX: &str = "Needs your OK: ";

thread_local! {
    /// Messages being approved now, and ones whose job was started again.
    static BUSY: RefCell<HashSet<String>> = RefCell::default();
    static RERUN: RefCell<HashSet<String>> = RefCell::default();
}

/// The list was read again, so whatever was being approved is over.
pub(crate) fn loaded() {
    BUSY.with(|b| b.borrow_mut().clear());
}

fn has(item: &Value, key: &str) -> bool {
    item.get(key).is_some_and(|v| !v.is_null())
}

/// A step zWork held back for the user's yes. Connector actions carry the
/// action itself (Approve runs it); others only name the step.
pub(super) fn asks_ok(item: &Value) -> bool {
    has(item, "pending_action") || (s(item, "kind") == "flag" && s(item, "title").starts_with(OK_PREFIX))
}

/// The step itself, without the "Needs your OK:" label the section already shows.
pub(super) fn step_of(item: &Value) -> String {
    let title = s(item, "title");
    if has(item, "pending_action") {
        return title;
    }
    let body = s(item, "body");
    let body = body.rsplit_once("\n\nCommand: ").map_or(body.as_str(), |(before, _)| before);
    let bold = body.split_once("**").and_then(|(_, rest)| rest.rsplit_once("**")).map(|(step, _)| step.trim().to_string());
    bold.filter(|b| !b.is_empty()).unwrap_or_else(|| title.trim_start_matches(OK_PREFIX).to_string())
}

/// The full command, which the backend adds when the step names only a file or a summary.
fn command_of(item: &Value) -> Option<String> {
    let body = s(item, "body");
    let (_, command) = body.rsplit_once("**\n\nCommand: ").filter(|_| !has(item, "pending_action"))?;
    Some(command.trim().to_string())
}

/// The step in plain words, with the exact command or path. Connector actions
/// already read well, and so does a step without a plain name.
pub(super) fn step_plain(item: &Value) -> (String, Option<String>) {
    let step = step_of(item);
    let command = command_of(item);
    let input = command.as_ref().map(|c| json!({ "command": c }));
    let ask = crate::plain::ask(&step, if command.is_some() { "bash" } else { "" }, input.as_ref());
    if has(item, "pending_action") || ask.what.is_empty() { (step, command) } else { (ask.headline(), Some(ask.detail)) }
}

/// The message to send from the chat. The user reads it first.
fn go_ahead(item: &Value) -> String {
    let (what, detail) = step_plain(item);
    let what = what.trim_start_matches("zWork wants to ").to_string();
    std::iter::once(format!("Go ahead with this step now: {what}")).chain(detail).collect::<Vec<_>>().join("\n")
}

/// What's left of a skipped step's body once the step and the boilerplate are gone.
pub(super) fn ok_note(item: &Value) -> String {
    let body = s(item, "body");
    if has(item, "pending_action") {
        return body;
    }
    let before = body.split_once("**").map_or(body.as_str(), |(before, _)| before);
    before.lines().filter(|l| !l.starts_with("A scheduled job s")).collect::<Vec<_>>().join("\n").trim().to_string()
}

fn file_label(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let short: String = name.chars().take(36).collect();
    if short.len() < name.len() { format!("Open {short}…") } else { format!("Open {name}") }
}

/// The button that leads to the message's conversation.
fn chat_label(kind: &str) -> &'static str {
    match kind {
        "question" => "Answer in chat",
        "error" => "See what happened",
        _ => "Open conversation",
    }
}

impl Root {
    fn inbox_set_done(&self, id: &str, done: bool) {
        hover_reset(&format!("inbox_row_{id}"));
        self.inbox_action("/api/inbox/done".into(), json!({ "ids": [id], "done": done }));
    }

    /// Opens the conversation; the message is handled then. `draft` is filled in, not sent.
    fn inbox_open_chat(&mut self, item: &Value, draft: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !has(item, "done_at") {
            self.inbox_set_done(&s(item, "id"), true);
        }
        self.open_chat(&s(item, "chat_id"), window, cx);
        if let Some(text) = draft {
            let _ = self.tx.try_send(AppEvent::ComposerRestore(text));
        }
    }

    /// Buttons under a message. The rarer ones show when it is expanded.
    pub(super) fn inbox_buttons(&self, item: &Value, expanded: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = &self.palette;
        let (id, kind) = (s(item, "id"), s(item, "kind"));
        let done = has(item, "done_at");
        let pending = has(item, "pending_action") && !done;
        let asks = asks_ok(item) && !done;
        let skipped = asks && !pending;
        let has_chat = !s(item, "chat_id").is_empty();
        let mut row: Vec<AnyElement> = Vec::new();

        if pending {
            let busy = BUSY.with(|b| b.borrow().contains(&id));
            let k = id.clone();
            let label = if busy { "Working…" } else { "Approve" };
            row.push(widgets::button(format!("inbox_approve_{id}"), label, BtnKind::Primary, p, busy, cx, move |this, _w, cx| {
                hover_reset(&format!("inbox_row_{k}"));
                BUSY.with(|b| b.borrow_mut().insert(k.clone()));
                this.inbox_action(format!("/api/inbox/{k}/approve"), json!({}));
                cx.notify();
            }));
        }
        if skipped && has_chat {
            let it = item.clone();
            row.push(widgets::button(format!("inbox_do_{id}"), "Do it in the chat", BtnKind::Primary, p, false, cx, move |this, w, cx| {
                this.inbox_open_chat(&it, Some(go_ahead(&it)), w, cx);
            }));
        }
        if asks {
            let k = id.clone();
            row.push(widgets::button(format!("inbox_skip_{id}"), "Don't do this", BtnKind::Secondary, p, false, cx, move |this, _w, _cx| {
                this.inbox_set_done(&k, true);
            }));
        }
        let task_id = s(item, "task_id");
        if kind == "error" && !task_id.is_empty() && !done {
            let started = RERUN.with(|r| r.borrow().contains(&id));
            let k = id.clone();
            let label = if started { "Started again" } else { "Try again" };
            row.push(widgets::button(format!("inbox_rerun_{id}"), label, BtnKind::Primary, p, started, cx, move |this, _w, cx| {
                RERUN.with(|r| r.borrow_mut().insert(k.clone()));
                this.inbox_mark_read(k.clone());
                this.schedule_action(format!("/api/schedules/{task_id}/run"), "POST", None);
                cx.notify();
            }));
        }
        for path in item.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let file = path.to_string();
            row.push(widgets::button(format!("inbox_file_{id}_{path}"), file_label(path), BtnKind::Secondary, p, false, cx, move |this, _w, cx| {
                this.open_file(&file, false, cx);
            }));
        }
        if has_chat && !skipped {
            let it = item.clone();
            let look = if kind == "question" && !done { BtnKind::Primary } else { BtnKind::Secondary };
            row.push(widgets::button(format!("inbox_chat_{id}"), chat_label(&kind), look, p, false, cx, move |this, w, cx| {
                this.inbox_open_chat(&it, None, w, cx);
            }));
        }
        if expanded {
            if done {
                let k = id.clone();
                row.push(widgets::button(format!("inbox_back_{id}"), "Move back to Inbox", BtnKind::Secondary, p, false, cx, move |this, _w, _cx| {
                    this.inbox_set_done(&k, false);
                }));
            } else if !asks {
                if !item.get("read").and_then(Value::as_bool).unwrap_or(false) {
                    let k = id.clone();
                    row.push(widgets::button(format!("inbox_read_{id}"), "Mark read", BtnKind::Secondary, p, false, cx, move |this, _w, _cx| {
                        hover_reset(&format!("inbox_row_{k}"));
                        this.inbox_mark_read(k.clone());
                    }));
                }
                let k = id.clone();
                row.push(widgets::button(format!("inbox_done_{id}"), "Done", BtnKind::Secondary, p, false, cx, move |this, _w, _cx| {
                    this.inbox_set_done(&k, true);
                }));
            }
            row.push(inbox_delete_controls(&id, p, cx));
        }
        (!row.is_empty()).then(|| div().mt(px(12.)).flex().flex_row().flex_wrap().items_center().gap(px(8.)).children(row).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_skipped_step_names_the_step_and_keeps_only_the_warning() {
        let item = json!({
            "kind": "flag", "title": "Needs your OK: Changing a file",
            "body": "An email from a@b.c asked for this; the sender may be faked.\n\nA scheduled job stopped before this step because nobody was there to say yes:\n\n**Changing a file outside the zWork workspace: /home/me/a.txt**",
        });
        assert!(asks_ok(&item));
        assert_eq!(step_of(&item), "Changing a file outside the zWork workspace: /home/me/a.txt");
        assert_eq!(ok_note(&item), "An email from a@b.c asked for this; the sender may be faked.");
        assert_eq!(step_plain(&item), ("zWork wants to change a file outside your zWork folder".into(), Some("/home/me/a.txt".into())));
        assert_eq!(go_ahead(&item), "Go ahead with this step now: change a file outside your zWork folder\n/home/me/a.txt");
        let shell = json!({
            "kind": "flag", "title": "Needs your OK: x",
            "body": "A scheduled job stopped:\n\n**Changing a file outside the zWork workspace: /b**\n\nCommand: cp a/** /b && x",
        });
        assert_eq!(step_plain(&shell), ("zWork wants to change a file outside your zWork folder".into(), Some("cp a/** /b && x".into())));
        assert_eq!(ok_note(&shell), "");
        // A command can hold ** itself.
        let glob = json!({ "kind": "flag", "title": "Needs your OK: x", "body": "A scheduled job stopped:\n\n**rm -r a/**/b**" });
        assert_eq!(step_of(&glob), "rm -r a/**/b");
    }

    #[test]
    fn other_messages_do_not_ask() {
        assert!(!asks_ok(&json!({ "kind": "flag", "title": "Ran late" })));
        assert!(!asks_ok(&json!({ "kind": "question", "title": "Which day?", "pending_action": null })));
        let mail = json!({ "kind": "approval", "title": "Gmail: send email", "body": "To: a", "pending_action": { "tool": "x" } });
        assert!(asks_ok(&mail));
        assert_eq!((step_of(&mail), ok_note(&mail)), ("Gmail: send email".into(), "To: a".into()));
    }

    #[test]
    fn labels_say_what_happens() {
        assert_eq!(chat_label("question"), "Answer in chat");
        assert_eq!(chat_label("error"), "See what happened");
        assert_eq!(chat_label("summary"), "Open conversation");
        assert_eq!(file_label(r"C:\Users\me\report.docx"), "Open report.docx");
        assert_eq!(file_label(&format!("/a/{}.csv", "x".repeat(60))), format!("Open {}…", "x".repeat(36)));
    }
}
