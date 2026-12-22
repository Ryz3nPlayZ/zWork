//! What you can do with an Inbox message (InboxPage.tsx `Message`).

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::{json, Value};

use super::*;
use crate::app::{AppEvent, Root};
use crate::model::s;
use crate::ui::widgets::{self, BtnKind};

pub(super) const OK_PREFIX: &str = "Needs your OK: ";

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
            let _ = self.tx.try_send(AppEvent::ComposerRestore { key: s(item, "chat_id"), text });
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

fn inbox_delete_controls(id: &str, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
    let del_id = id.to_string();
    let controls = confirm_delete_button(
        format!("inbox_del_{del_id}"),
        format!("inbox_del_confirm_{del_id}"),
        "Delete",
        p,
        cx,
        move |this, _w, _cx| {
            hover_reset(&format!("inbox_row_{del_id}"));
            this.inbox_action("/api/inbox/delete".into(), json!({ "ids": [del_id.clone()] }));
        },
    );
    div().flex().flex_row().items_center().gap(px(6.)).children(controls).into_any_element()
}

impl Root {
    #[allow(dead_code)]
    fn refresh_inbox(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api.list_inbox().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::InboxLoaded(r)).await;
        });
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

    fn inbox_row(&self, item: &Value, last: bool, cx: &mut Context<Root>) -> AnyElement {
        let p = self.palette;
        let id = s(item, "id");
        let asks_ok = inbox::asks_ok(item);
        let (title, body) = if asks_ok {
            let (title, detail) = inbox::step_plain(item);
            let note = inbox::ok_note(item);
            (title, detail.map(|d| crate::plain::keep_paths_whole(&d)).into_iter().chain((!note.is_empty()).then_some(note)).collect::<Vec<_>>().join("\n"))
        } else {
            (pick_str(item, &["title"]).unwrap_or_else(|| "Untitled".into()), pick_str(item, &["body"]).unwrap_or_default())
        };
        let kind = pick_str(item, &["kind"]).unwrap_or_default();
        let read = item.get("read").and_then(Value::as_bool).unwrap_or(false);
        let created = item.get("created_at").and_then(Value::as_i64).unwrap_or(0);
        let done = item.get("done_at").map(|v| !v.is_null()).unwrap_or(false);
        let base_source = self.inbox_source(item);
        let exp_key = format!("inbox_{id}");
        let expanded = ui_expanded(&exp_key);
        let unread = !read && !done;
        let asks = asks_ok && !done;
        let strong = unread || asks;
        let buttons = self.inbox_buttons(item, expanded, cx);
        let is_error = kind == "error";
        let (icon, icon_color) = match kind.as_str() {
            "error" => (IconName::TriangleAlert, p.error),
            "question" => (IconName::MessageCircleQuestionMark, p.info),
            _ => (IconName::Sparkles, p.ink),
        };
        let exp_click = exp_key.clone();
        let list_card_bg = p.paper_raised;
        let row_hover = p.paper_raised.blend(p.overlay_hover);

        hover_bg(format!("inbox_row_{id}"), list_card_bg, row_hover, cx, move |el, cx| {
            // Left gutter: unread accent dot (upstream `bg-accent` 6px dot).
            let dot = div()
                .flex()
                .flex_none()
                .justify_center()
                .w(px(6.))
                .pt(px(12.))
                .when(unread, |d| d.child(div().size(px(6.)).rounded_full().bg(p.accent)));

            // 30px round icon: sunken circle with hairline; glyph carries the tone.
            let badge_icon = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(30.))
                .mt(px(1.))
                .rounded_full()
                .border_1()
                .border_color(p.line)
                .bg(p.paper_sunken)
                .child(widgets::icon(icon, icon_color, 16.));

            // Message body: title, source line, clamped text; click toggles expansion.
            let mut clickable = div()
                .id(SharedString::from(format!("inbox_head_{id}")))
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .cursor_pointer()
                .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                    ui_toggle(&exp_click);
                    cx.notify();
                }))
                .child(
                    div()
                        .w_full()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(if strong { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(if strong { p.ink } else { p.ink_soft })
                        .whitespace_normal()
                        .child(title.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .w_full()
                        .when(is_error, |d| {
                            d.child(widgets::icon(IconName::TriangleAlert, p.error, 14.))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .text_color(p.ink_muted)
                                        .child("Didn't finish,"),
                                )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(p.ink_muted)
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(base_source.clone()),
                        ),
                );
            if !body.is_empty() {
                if expanded {
                    clickable = clickable.child(
                        div().mt(px(8.)).max_w(px(620.)).child(fade_in(
                            div()
                                .text_size(px(13.))
                                .line_height(px(21.))
                                .text_color(p.ink_soft)
                                .whitespace_normal()
                                .child(body.clone()),
                            format!("inbox_body_{id}"),
                            180,
                            4.0,
                        )),
                    );
                } else {
                    clickable = clickable.child(
                        div()
                            .mt(px(8.))
                            .max_w(px(620.))
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(p.ink_soft)
                            .line_clamp(2)
                            .child(body.clone()),
                    );
                }
            }

            // Right cluster: quiet row actions + time + chevron.
            let mut right = div().flex().flex_none().flex_row().items_center().gap(px(2.));
            if !asks {
                if done {
                    let k = id.clone();
                    right = right.child(row_icon_btn(
                        format!("inbox_quick_undo_{id}"),
                        IconName::Undo2,
                        &p,
                        cx,
                        move |this, _w, _cx| {
                            hover_reset(&format!("inbox_row_{k}"));
                            this.inbox_action("/api/inbox/done".into(), json!({ "ids": [k.clone()], "done": false }));
                        },
                    ));
                } else {
                    let k = id.clone();
                    right = right.child(row_icon_btn(
                        format!("inbox_quick_done_{id}"),
                        IconName::Check,
                        &p,
                        cx,
                        move |this, _w, _cx| {
                            hover_reset(&format!("inbox_row_{k}"));
                            this.inbox_action("/api/inbox/done".into(), json!({ "ids": [k.clone()], "done": true }));
                        },
                    ));
                }
            }
            right = right.child(
                div()
                    .ml(px(6.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .whitespace_nowrap()
                    .child(rel_time(created)),
            );
            right = right.child(widgets::icon(
                if expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                p.ink_faint,
                14.,
            ));

            let mut col = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .child(div().flex().flex_row().items_start().gap(px(8.)).w_full().child(clickable).child(right));

            col = col.children(buttons);

            el.flex()
                .flex_row()
                .items_start()
                .gap(px(12.))
                .w_full()
                .px(px(20.))
                .py(px(16.))
                .when(!last, |d| d.border_b_1().border_color(p.line_soft))
                .child(dot)
                .child(badge_icon)
                .child(col)
        })
    }

    pub(crate) fn render_inbox(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let items = self.inbox.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let unread = self.inbox.get("unread_count").and_then(Value::as_u64).unwrap_or(0);
        let tab = ui_inbox_tab();

        let open_items: Vec<&Value> = items
            .iter()
            .filter(|i| i.get("done_at").map(|v| v.is_null()).unwrap_or(true))
            .collect();
        let done_items: Vec<&Value> = items
            .iter()
            .filter(|i| i.get("done_at").map(|v| !v.is_null()).unwrap_or(false))
            .collect();
        let needs_ok: Vec<&Value> = open_items
            .iter()
            .copied()
            .filter(|i| inbox::asks_ok(i))
            .collect();
        let waiting_count = needs_ok.len();
        let unread_open = open_items
            .iter()
            .filter(|i| !i.get("read").and_then(Value::as_bool).unwrap_or(false))
            .count();

        let subtitle = if tab == 1 {
            "What you've handled. Move a message back if it needs another look.".to_string()
        } else if waiting_count > 0 {
            if waiting_count == 1 {
                "One step is waiting for your OK.".to_string()
            } else {
                format!("{waiting_count} steps are waiting for your OK.")
            }
        } else if unread_open > 0 || unread > 0 {
            let n = unread_open.max(unread as usize);
            format!("{n} new {} from zWork.", if n == 1 { "message" } else { "messages" })
        } else {
            "What zWork has to tell you: results from scheduled tasks and steps that need your OK.".to_string()
        };

        // Header actions: Mark all read (when unread) + Clear inbox / Clear done
        // (two-step confirm, upstream `useConfirm` stand-in).
        let clear_targets: Vec<String> = if tab == 1 {
            done_items.iter().map(|i| s(i, "id")).filter(|x| !x.is_empty()).collect()
        } else {
            open_items.iter().map(|i| s(i, "id")).filter(|x| !x.is_empty()).collect()
        };
        let show_mark_all = tab == 0 && (unread > 0 || unread_open > 0) && !open_items.is_empty();
        let clear_label = if tab == 1 { "Clear done" } else { "Clear inbox" };
        let actions: Option<AnyElement> = if show_mark_all || !clear_targets.is_empty() {
            let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.));
            if show_mark_all {
                row = row.child(vbtn(
                    "inbox_all_read",
                    Some(IconName::CheckCheck),
                    "Mark all read",
                    VBtn::Secondary,
                    false,
                    &p,
                    cx,
                    |this, _w, _cx| {
                        clear_hover_state();
                        this.inbox_action("/api/inbox/all-read".into(), json!({}));
                    },
                ));
            }
            if !clear_targets.is_empty() {
                if ui_expanded("inbox_clear_confirm") {
                    row = row.child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(p.ink_muted)
                            .child(format!("Clear {} messages?", clear_targets.len())),
                    );
                    let ids = clear_targets.clone();
                    row = row.child(vbtn(
                        "inbox_clear_yes",
                        None,
                        clear_label,
                        VBtn::Danger,
                        false,
                        &p,
                        cx,
                        move |this, _w, cx| {
                            ui_set_expanded("inbox_clear_confirm", false);
                            clear_hover_state();
                            this.inbox_action("/api/inbox/delete".into(), json!({ "ids": ids.clone() }));
                            cx.notify();
                        },
                    ));
                    row = row.child(vbtn(
                        "inbox_clear_cancel",
                        None,
                        "Cancel",
                        VBtn::Ghost,
                        false,
                        &p,
                        cx,
                        |_this, _w, cx| {
                            ui_set_expanded("inbox_clear_confirm", false);
                            cx.notify();
                        },
                    ));
                } else {
                    row = row.child(vbtn(
                        "inbox_clear",
                        Some(IconName::Trash),
                        clear_label,
                        VBtn::Danger,
                        false,
                        &p,
                        cx,
                        |_this, _w, cx| {
                            ui_set_expanded("inbox_clear_confirm", true);
                            cx.notify();
                        },
                    ));
                }
            }
            Some(row.into_any_element())
        } else {
            None
        };

        let toolbar = if !items.is_empty() {
            Some(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .w_full()
                    .child(segmented(
                        "inbox_tab",
                        &[
                            (0u8, "Inbox", Some(open_items.len())),
                            (1u8, "Done", Some(done_items.len())),
                        ],
                        &tab,
                        &p,
                        cx,
                        |_this, v, _w, cx| {
                            ui_set_inbox_tab(v);
                            cx.notify();
                        },
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut content = div().flex().flex_col().w_full().gap(px(24.));

        if items.is_empty() {
            let empty = if self.inbox_loaded {
                self.empty_state(
                    IconName::Inbox,
                    "Nothing new",
                    "When a scheduled task finishes, or zWork needs a decision from you, it writes to you here.",
                    Some(widgets::button(
                        "inbox_empty_schedule",
                        "Schedule a task",
                        BtnKind::Secondary,
                        &p,
                        false,
                        cx,
                        |this, window, cx| {
                            clear_hover_state();
                            this.open_view(View::Scheduled, window, cx);
                        },
                    )),
                )
            } else {
                self.empty_state(IconName::Inbox, "Loading inbox…", "Checking what zWork has for you.", None)
            };
            content = content.child(empty);
        } else if tab == 1 {
            if done_items.is_empty() {
                content = content.child(self.empty_state(
                    IconName::Check,
                    "Nothing done yet",
                    "A message moves here once you approve it, turn it down, open its conversation or mark it done.",
                    None,
                ));
            } else {
                let total = done_items.len();
                let rows: Vec<AnyElement> = done_items
                    .iter()
                    .enumerate()
                    .map(|(i, it)| self.inbox_row(it, i + 1 == total, cx))
                    .collect();
                content = content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .w_full()
                        .child(section_heading(&p, "Done", Some(total), None))
                        .child(self.today_list_card(rows)),
                );
            }
        } else {
            let rest: Vec<&Value> = open_items
                .iter()
                .copied()
                .filter(|i| !inbox::asks_ok(i))
                .collect();
            if open_items.is_empty() {
                content = content.child(self.empty_state(
                    IconName::CheckCheck,
                    "All caught up",
                    "Everything zWork sent you is handled. It stays under Done if you need it again.",
                    None,
                ));
            } else {
                if !needs_ok.is_empty() {
                    let total = needs_ok.len();
                    let rows: Vec<AnyElement> = needs_ok
                        .iter()
                        .enumerate()
                        .map(|(i, it)| self.inbox_row(it, i + 1 == total, cx))
                        .collect();
                    content = content.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .w_full()
                            .child(section_heading(
                                &p,
                                "Needs your OK",
                                None,
                                Some("zWork stopped before these steps because nobody was there to say yes."),
                            ))
                            .child(self.today_list_card(rows)),
                    );
                }
                let today: Vec<&Value> = rest.iter().copied().filter(|i| is_today_ms(i.get("created_at").and_then(Value::as_i64).unwrap_or(0))).collect();
                let earlier: Vec<&Value> = rest.iter().copied().filter(|i| !is_today_ms(i.get("created_at").and_then(Value::as_i64).unwrap_or(0))).collect();
                for (label, group) in [("Today", today), ("Earlier", earlier)] {
                    if group.is_empty() {
                        continue;
                    }
                    let total = group.len();
                    let rows: Vec<AnyElement> = group
                        .iter()
                        .enumerate()
                        .map(|(i, it)| self.inbox_row(it, i + 1 == total, cx))
                        .collect();
                    content = content.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .w_full()
                            .child(section_heading(&p, label, Some(total), None))
                            .child(self.today_list_card(rows)),
                    );
                }
            }
        }

        self.page_shell_full("inbox_scroll", "Inbox", &subtitle, actions, toolbar, content.into_any_element())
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
