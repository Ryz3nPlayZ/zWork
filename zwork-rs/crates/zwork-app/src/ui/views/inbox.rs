//! What you can do with an Inbox message (InboxPage.tsx `Message`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use serde_json::{json, Value};

use super::*;
use crate::app::{AppEvent, Root};
use crate::model::s;
use crate::ui::page::{act, button, Confirm, Kind};

pub(super) const OK_PREFIX: &str = "Needs your OK: ";

thread_local! {
    /// Messages being approved now, and ones whose job was started again.
    static BUSY: RefCell<HashSet<String>> = RefCell::default();
    static RERUN: RefCell<HashSet<String>> = RefCell::default();
    static GONE: RefCell<HashMap<String, (Gone, Instant)>> = RefCell::default();
}

fn is_read(item: &Value) -> bool {
    item.get("read").and_then(Value::as_bool).unwrap_or(false)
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

/// What just happened to a message; its row says so for a few seconds.
#[derive(Clone, Copy, PartialEq)]
enum Gone {
    Approved,
    Stopped,
    Done,
}

const SAY_FOR: Duration = Duration::from_secs(5);

/// The request that opens by itself when you come to the Inbox: the first one, until
/// any request was opened, closed or answered. After an answer nothing opens by itself,
/// so a second click on Approve can't land on a request nobody has read.
fn opens_itself(items: &[Value], touched: impl Fn(&str) -> bool) -> Option<String> {
    if items.iter().any(|i| touched(&s(i, "id"))) {
        return None;
    }
    items.iter().find(|i| !has(i, "done_at") && asks_ok(i)).map(|i| s(i, "id"))
}

impl Root {
    fn inbox_set_done(&self, id: &str, done: bool) {
        self.inbox_action("/api/inbox/done".into(), json!({ "ids": [id], "done": done }));
    }

    /// Says for five seconds what happened to a message, in its place.
    fn inbox_say(&self, id: &str, what: Gone, cx: &mut Context<Self>) {
        GONE.with(|g| g.borrow_mut().insert(id.to_string(), (what, Instant::now())));
        ui_set_expanded(&format!("inbox_{id}"), false);
        cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            cx.background_executor().timer(SAY_FOR + Duration::from_millis(50)).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    /// The list was read again, so whatever was being approved went through or failed.
    pub(crate) fn inbox_arrived(&mut self, cx: &mut Context<Self>) {
        let ids = BUSY.with(|b| std::mem::take(&mut *b.borrow_mut()));
        if self.inbox_failed {
            return;
        }
        let items = self.inbox.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        for id in ids {
            if !items.iter().any(|i| s(i, "id") == id && asks_ok(i) && !has(i, "done_at")) {
                self.inbox_say(&id, Gone::Approved, cx);
            }
        }
    }

    /// Opens the conversation; the message is handled then. `draft` is filled in, not sent.
    fn inbox_open_chat(&mut self, item: &Value, draft: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !has(item, "done_at") {
            self.inbox_set_done(&s(item, "id"), true);
        }
        self.open_chat(&s(item, "chat_id"), window, cx);
        if let Some(text) = draft {
            let _ = self.tx.try_send(AppEvent::ComposerRestore { key: s(item, "chat_id"), text });
        }
    }

    fn inbox_action(&self, path: String, body: Value) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            // An approved step can still fail; the answer says so.
            let failed = match api.post(&path, body).await {
                Ok(v) => crew::answer_error(&v),
                Err(e) => Some(api_error_text(&e)),
            };
            if let Some(why) = failed {
                let _ = tx.send(AppEvent::Toast(why)).await;
            }
            let r = api.list_inbox().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::InboxLoaded(r)).await;
        });
    }

    fn inbox_mark_read(&self, id: String) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let _ = api.patch(&format!("/api/inbox/{id}"), json!({ "read": true })).await;
            let r = api.list_inbox().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::InboxLoaded(r)).await;
        });
    }

    /// Where a message came from: its task, a chat, or zWork itself.
    pub(super) fn inbox_source(&self, item: &Value) -> String {
        let task_id = s(item, "task_id");
        let tasks = self.schedules.get("tasks").and_then(Value::as_array);
        tasks
            .and_then(|a| a.iter().find(|t| !task_id.is_empty() && s(t, "id") == task_id))
            .map(|t| s(t, "title"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| if s(item, "chat_id").is_empty() { "From zWork".into() } else { "From a conversation".into() })
    }

    /// Buttons under an open message.
    fn inbox_buttons(&self, item: &Value, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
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
            let label = if busy { "Approving…" } else { "Approve" };
            row.push(button(format!("inbox_approve_{id}"), label, Kind::Primary).disabled(busy).on(p, window, cx, move |this, _w, cx| {
                BUSY.with(|b| b.borrow_mut().insert(k.clone()));
                this.inbox_action(format!("/api/inbox/{k}/approve"), json!({}));
                cx.notify();
            }));
        }
        if skipped && has_chat {
            let it = item.clone();
            row.push(button(format!("inbox_do_{id}"), "Do it in the chat", Kind::Primary).on(p, window, cx, move |this, w, cx| {
                this.inbox_open_chat(&it, Some(go_ahead(&it)), w, cx);
            }));
        }
        if asks {
            let k = id.clone();
            row.push(button(format!("inbox_skip_{id}"), "Don't do this", Kind::Secondary).on(p, window, cx, move |this, _w, cx| {
                this.inbox_set_done(&k, true);
                this.inbox_say(&k, Gone::Stopped, cx);
            }));
        }
        let task_id = s(item, "task_id");
        if kind == "error" && !task_id.is_empty() && !done {
            let started = RERUN.with(|r| r.borrow().contains(&id));
            let k = id.clone();
            let label = if started { "Started again" } else { "Try again" };
            row.push(button(format!("inbox_rerun_{id}"), label, Kind::Primary).disabled(started).on(p, window, cx, move |this, _w, cx| {
                RERUN.with(|r| r.borrow_mut().insert(k.clone()));
                this.inbox_mark_read(k.clone());
                this.schedule_action(format!("/api/schedules/{task_id}/run"), "POST", None);
                cx.notify();
            }));
        }
        for path in item.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let file = path.to_string();
            row.push(button(format!("inbox_file_{id}_{path}"), file_label(path), Kind::Secondary).on(p, window, cx, move |this, _w, cx| {
                this.open_file(&file, false, cx);
            }));
        }
        if has_chat && !skipped {
            let it = item.clone();
            let look = if kind == "question" && !done { Kind::Primary } else { Kind::Secondary };
            row.push(button(format!("inbox_chat_{id}"), chat_label(&kind), look).on(p, window, cx, move |this, w, cx| {
                this.inbox_open_chat(&it, None, w, cx);
            }));
        }
        row
    }

    /// "…" of one message.
    fn inbox_menu(&self, item: &Value, title: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = s(item, "id");
        let done = has(item, "done_at");
        let mut menu = Vec::new();
        if !done && !is_read(item) {
            let k = id.clone();
            menu.push(page::menu_item("Mark as read", IconName::CheckCheck, move |this, _, _| this.inbox_mark_read(k.clone())));
        }
        if done {
            let k = id.clone();
            menu.push(page::menu_item("Move back to Inbox", IconName::Undo2, move |this, _, _| this.inbox_set_done(&k, false)));
        } else if !asks_ok(item) {
            let k = id.clone();
            menu.push(page::menu_item("Move to Done", IconName::Check, move |this, _, cx| this.inbox_move_to_done(&k, cx)));
        }
        let k = id.clone();
        menu.push(page::danger_item("Delete…", IconName::Trash, move |this, _, cx| {
            let ids = vec![k.clone()];
            let question = Confirm {
                title: "Delete this message?".into(),
                body: "It can't be brought back.".into(),
                keep: "Keep it".into(),
                confirm: "Delete".into(),
                action: act(move |this, _, _| this.inbox_action("/api/inbox/delete".into(), json!({ "ids": ids }))),
            };
            this.ask(question, cx);
        }));
        page::row_menu(format!("inbox_more_{id}"), format!("More for {title}"), menu, &self.palette, window, cx)
    }

    fn inbox_move_to_done(&self, id: &str, cx: &mut Context<Self>) {
        self.inbox_set_done(id, true);
        self.inbox_say(id, Gone::Done, cx);
    }

    /// What an open message shows: the exact step for a request, else its text, then its buttons.
    fn inbox_body(&self, item: &Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(item, "id");
        let text = if asks_ok(item) {
            let note = ok_note(item);
            let detail = step_plain(item).1.map(|d| crate::plain::keep_paths_whole(&d));
            let text = detail.into_iter().chain((!note.is_empty()).then_some(note)).collect::<Vec<_>>().join("\n");
            (!text.is_empty()).then(|| {
                div()
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper)
                    .px(px(14.))
                    .py(px(12.))
                    .child(div().max_w(px(620.)).text_size(px(13.)).line_height(px(20.)).text_color(p.ink).child(text))
                    .into_any_element()
            })
        } else {
            let body = s(item, "body");
            (!body.trim().is_empty()).then(|| {
                let words = crate::ui::markdown_view::render_markdown(&body, &p, &format!("inbox_text_{id}"), None, window, cx);
                div().max_w(px(620.)).child(words).into_any_element()
            })
        };
        let buttons = self.inbox_buttons(item, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .children(text)
            .when(!buttons.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(8.)).children(buttons)))
            .into_any_element()
    }

    fn inbox_row(&self, item: &Value, gone: Option<Gone>, open_first: Option<&str>, window: &mut Window, cx: &mut Context<Root>) -> page::Row {
        let p = self.palette;
        let id = s(item, "id");
        let asks = asks_ok(item);
        let title = if asks { step_plain(item).0 } else { pick_str(item, &["title"]).unwrap_or_else(|| "Untitled".into()) };
        let row = page::list_row(format!("inbox_{id}"), title.clone());
        if let Some(gone) = gone {
            let text = match gone {
                Gone::Approved => "Approved. zWork is carrying on.",
                Gone::Stopped => "Stopped.",
                Gone::Done => "Moved to Done.",
            };
            if gone == Gone::Approved {
                let said = div().flex().items_center().w_full().min_h(px(52.)).px(px(12.)).text_size(px(13.)).text_color(p.ink_soft).child(text);
                return row.instead(said.into_any_element());
            }
            return row.instead(page::undo_row(format!("inbox_undo_{id}"), text, &p, window, cx, move |this, _, cx| {
                GONE.with(|g| g.borrow_mut().remove(&id));
                this.inbox_set_done(&id, false);
                cx.notify();
            }));
        }
        let done = has(item, "done_at");
        let unread = !done && !is_read(item);
        let created = item.get("created_at").and_then(Value::as_i64).unwrap_or(0);
        let day = day_word(created);
        let when = if day == "today" { time_of_ms(created) } else { day };
        let key = format!("inbox_{id}");
        let open = ui_opened(&key).unwrap_or(open_first == Some(&id));
        let body = open.then(|| self.inbox_body(item, window, cx));
        let k = id.clone();
        let mut row = row.strong(unread || (asks && !done)).body(body).open(move |this, _, cx| {
            ui_set_expanded(&key, !open);
            if unread && !open {
                this.inbox_mark_read(k.clone());
            }
            cx.notify();
        });
        row = if asks {
            let source = self.inbox_source(item);
            let from = if source.starts_with("From ") { "" } else { "From " };
            row.second(format!("{from}{source}, {when}"))
        } else {
            row.second(self.inbox_source(item)).trailing(page::row_note(&p, capital(&when)))
        };
        if s(item, "kind") == "error" {
            row = row.problem("Didn't finish.");
        }
        if !asks && !done {
            let mark = div().id(SharedString::from(format!("inbox_new_{id}"))).flex_none().size(px(7.)).rounded_full();
            let mark = if unread { mark.role(Role::Image).aria_label("Unread").bg(p.ink) } else { mark };
            row = row.leading(mark.into_any_element());
            let k = id.clone();
            row = row.trailing(page::icon_button(format!("inbox_done_{id}"), IconName::Check, "Move to Done", &p, window, cx, move |this, _, cx| {
                this.inbox_move_to_done(&k, cx)
            }));
        }
        row.trailing(self.inbox_menu(item, &title, window, cx))
    }

    pub(crate) fn render_inbox(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let items = self.inbox.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let tab = ui_inbox_tab();
        let gone = |i: &Value| GONE.with(|g| g.borrow().get(&s(i, "id")).filter(|(_, at)| at.elapsed() < SAY_FOR).map(|(what, _)| *what));
        let (done, open): (Vec<&Value>, Vec<&Value>) = items.iter().partition(|i| has(i, "done_at"));
        let first = opens_itself(&items, |id| ui_opened(&format!("inbox_{id}")).is_some());
        let mut list = |rows: Vec<&Value>, window: &mut Window, cx: &mut Context<Self>| {
            let rows = rows.into_iter().map(|i| self.inbox_row(i, gone(i).filter(|_| tab == 0), first.as_deref(), window, cx)).collect();
            page::list_group(rows, &p, window, cx)
        };

        let mut content = div().flex().flex_col().flex_1().w_full().gap(px(32.));
        if !items.is_empty() {
            let tabs = [(0u8, "Inbox", Some(open.len())), (1u8, "Done", Some(done.len()))];
            content = content.child(div().flex().child(segmented("inbox_tab", &tabs, &tab, &p, cx, |_this, v, _w, cx| {
                ui_set_inbox_tab(v);
                cx.notify();
            })));
        }
        if items.is_empty() {
            content = content.child(if self.inbox_failed {
                page::error_note("inbox_retry", "zWork couldn't load your inbox.", &p, window, cx, |this, _, cx| this.spawn_load_view(View::Inbox, cx))
            } else if !self.inbox_loaded {
                page::loading_row("inbox_loading", "Loading your inbox…", &p)
            } else {
                let go = button("inbox_empty_schedule", "Schedule a task", Kind::Secondary).icon(IconName::CalendarClock).on(&p, window, cx, |this, window, cx| this.open_view(View::Scheduled, window, cx));
                let logo = if p.is_dark { "brand/zwork-paper.svg" } else { "brand/zwork-ink.svg" };
                let tile = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(40.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper)
                    .child(svg().path(logo).size(px(22.)).text_color(p.ink_muted).opacity(0.6))
                    .into_any_element();
                let body = "When a scheduled task finishes, or zWork needs a decision from you, it writes to you here.";
                self.fill_page(self.empty_state_with(tile, "Nothing new", body, Some(go)))
            });
        } else if tab == 1 {
            content = content.child(if done.is_empty() {
                self.page_empty(IconName::Check, "Nothing done yet", "A message moves here once you approve it, turn it down, open its conversation or mark it done.", None)
            } else {
                list(done.clone(), window, cx)
            });
        } else {
            // A message that was just dealt with keeps its place for a moment.
            let request = |i: &Value| match gone(i) {
                Some(what) => what != Gone::Done,
                None => asks_ok(i),
            };
            let shown: Vec<&Value> = items.iter().filter(|i| !has(i, "done_at") || gone(i).is_some()).collect();
            let (asks, rest): (Vec<&Value>, Vec<&Value>) = shown.iter().partition(|i| request(i));
            let (today, earlier): (Vec<&Value>, Vec<&Value>) = rest.into_iter().partition(|i| is_today_ms(i.get("created_at").and_then(Value::as_i64).unwrap_or(0)));
            if shown.is_empty() {
                content = content.child(self.page_empty(IconName::CheckCheck, "All caught up", "Everything zWork sent you is handled. It stays under Done if you need it again.", None));
            }
            let count = |rows: &[&Value]| Some(rows.iter().filter(|i| gone(i).is_none()).count());
            if !asks.is_empty() {
                let why = "zWork stops here and waits, because nobody was there to say yes.";
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().mt(px(-4.)).text_size(px(12.)).line_height(px(18.)).text_color(p.ink_soft).child(why))
                    .child(list(asks.clone(), window, cx));
                content = content.child(page::section(&p, "Needs your OK", count(&asks), None, body));
            }
            for (label, group) in [("Today", today), ("Earlier", earlier)] {
                if !group.is_empty() {
                    content = content.child(page::section(&p, label, count(&group), None, list(group.clone(), window, cx)));
                }
            }
        }

        let asking = open.iter().filter(|i| asks_ok(i)).count();
        let unread = open.iter().filter(|i| !is_read(i)).count();
        let subtitle = if tab == 1 {
            "What you've handled. Move a message back if it needs another look.".to_string()
        } else if asking > 0 {
            if asking == 1 { "One step is waiting for your OK.".to_string() } else { format!("{asking} steps are waiting for your OK.") }
        } else if unread > 0 {
            format!("{unread} new {} from zWork.", if unread == 1 { "message" } else { "messages" })
        } else {
            "What zWork has to tell you: results from scheduled tasks and steps that need your OK.".to_string()
        };
        let mut shell = page::page_shell("inbox_scroll", "Inbox", subtitle);
        if tab == 0 && open.iter().any(|i| !is_read(i)) {
            shell = shell.action(button("inbox_all_read", "Mark all read", Kind::Secondary).on(&p, window, cx, |this, _w, _cx| {
                this.inbox_action("/api/inbox/all-read".into(), json!({}));
            }));
        }
        let ids: Vec<String> = if tab == 1 { &done } else { &open }.iter().map(|i| s(i, "id")).filter(|x| !x.is_empty()).collect();
        let waiting = tab == 0 && open.iter().any(|i| asks_ok(i));
        if !ids.is_empty() {
            let (label, word) = if tab == 1 { ("Clear done…", "Clear done") } else { ("Clear inbox…", "Clear inbox") };
            let clear = page::danger_item(label, IconName::Trash, move |this, _, cx| {
                let ids = ids.clone();
                let n = ids.len();
                let question = Confirm {
                    title: format!("Clear {n} {}?", if n == 1 { "message" } else { "messages" }).into(),
                    body: if waiting { "They are deleted for good, also the ones that wait for your OK." } else { "They are deleted for good." }.into(),
                    keep: "Keep them".into(),
                    confirm: word.into(),
                    action: act(move |this, _, _| this.inbox_action("/api/inbox/delete".into(), json!({ "ids": ids }))),
                };
                this.ask(question, cx);
            });
            shell = shell.action(page::row_menu("inbox_more", "More for the Inbox", vec![clear], &p, window, cx));
        }
        shell.body(self, content, window, cx)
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
    fn only_the_first_request_opens_itself_and_never_after_an_answer() {
        let items = [json!({ "id": "a", "kind": "summary" }), json!({ "id": "b", "pending_action": {} }), json!({ "id": "c", "pending_action": {} })];
        assert_eq!(opens_itself(&items, |_| false).as_deref(), Some("b"));
        assert_eq!(opens_itself(&items, |id| id == "b"), None);
        let handled = [json!({ "id": "b", "pending_action": {}, "done_at": 1 })];
        assert_eq!(opens_itself(&handled, |_| false), None);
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
