//! Settings -> Memory: what zWork remembers between chats.
//! Mirrors the React `MemoryPanel`: the on/off switch, the saved memories
//! (search, add, edit, forget), the memory folder and "Forget everything".
//!
//! State lives here, like `computer.rs`; it loads when the page opens.

use std::sync::Mutex;

use chrono::Datelike;
use gpui_kit::component::input::TextareaState;
use serde_json::{json, Value};

use super::connectors::{error_line, muted};
use super::*;
use crate::runtime::runtime;

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

const KINDS: [(&str, &str); 5] = [("preference", "Preference"), ("person", "Person"), ("decision", "Decision"), ("plan", "Plan"), ("fact", "Fact")];

/// `memoryKindLabel` in Settings.tsx.
pub(crate) fn kind_label(kind: &str) -> String {
    if let Some((_, l)) = KINDS.iter().find(|(id, _)| *id == kind) {
        return (*l).to_string();
    }
    let mut c = kind.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => "Fact".into(),
    }
}

/// `memorySourceLabel` in Settings.tsx.
pub(crate) fn source_label(source: &str) -> String {
    match source {
        "you" => "Added by you".into(),
        "chat" => "From a chat".into(),
        "scheduled job" => "From a scheduled job".into(),
        "meeting" => "From a meeting".into(),
        "earlier memory" => "From before".into(),
        "" => String::new(),
        other => format!("From {other}"),
    }
}

/// `memoryDate`: "Mar 4", with the year when it isn't this year.
pub(crate) fn date_label(iso: &str, this_year: i32) -> String {
    let Ok(d) = chrono::DateTime::parse_from_rfc3339(iso) else { return String::new() };
    let d = d.with_timezone(&chrono::Local);
    if d.year() == this_year {
        d.format("%b %-d").to_string()
    } else {
        d.format("%b %-d, %Y").to_string()
    }
}

/// `memoryPreview`: the note as plain text, without headings, list marks, [tags] or [[link]] brackets.
pub(crate) fn preview(body: &str) -> String {
    body.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .map(|l| {
            let mut t = l.trim();
            if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                t = rest.trim_start();
                if t.starts_with('[') && !t.starts_with("[[") {
                    if let Some(end) = t.find(']') {
                        t = t[end + 1..].trim_start();
                    }
                }
            }
            t.replace("[[", "").replace("]]", "").trim().to_string()
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The search box filter: title, body, kind and tags, ignoring case.
pub(crate) fn matches(e: &Value, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let tags: Vec<&str> = e.get("tags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    format!("{}\n{}\n{}\n{}", str_of(e, "title"), str_of(e, "body"), str_of(e, "kind"), tags.join(" ")).to_lowercase().contains(&q)
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

struct State {
    /// None while loading (or when loading failed).
    entries: Option<Vec<Value>>,
    folder: String,
    load_failed: bool,
    /// The memory being edited; Some("") while adding one.
    editing: Option<String>,
    kind: String,
    saving: bool,
    form_error: Option<String>,
    error: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    entries: None,
    folder: String::new(),
    load_failed: false,
    editing: None,
    kind: String::new(),
    saving: false,
    form_error: None,
    error: None,
});

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

#[derive(Clone)]
struct Inputs {
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    search: Entity<InputState>,
}

thread_local! {
    static INPUTS: RefCell<Option<Inputs>> = const { RefCell::new(None) };
}

fn inputs(window: &mut Window, cx: &mut Context<Root>) -> Inputs {
    if let Some(i) = INPUTS.with(|i| i.borrow().clone()) {
        return i;
    }
    let i = Inputs {
        title: cx.new(|cx| InputState::new(window, cx).placeholder("What to remember, in a few words")),
        body: cx.new(|cx| TextareaState::new(window, cx).placeholder("Details (optional)").auto_grow(3, 8)),
        search: cx.new(|cx| InputState::new(window, cx).placeholder("Search memories")),
    };
    cx.observe(&i.search, |_this, _e, cx| cx.notify()).detach();
    INPUTS.with(|x| *x.borrow_mut() = Some(i.clone()));
    i
}

impl Root {
    /// Re-render once a background task finishes.
    fn memory_notify_when_done(&self, rx: async_channel::Receiver<()>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            if rx.recv().await.is_ok() {
                let _ = this.update(cx, |_root, cx| cx.notify());
            }
        })
        .detach();
    }

    /// Loads the saved memories (when the page opens and on "Try again").
    pub(crate) fn memory_open(&mut self, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let r = api.get("/api/memory").await;
            with(|s| match r {
                Ok(v) => {
                    s.entries = Some(v.get("entries").and_then(Value::as_array).cloned().unwrap_or_default());
                    s.folder = str_of(&v, "folder");
                    s.load_failed = false;
                }
                Err(_) => s.load_failed = true,
            });
            let _ = tx.send(()).await;
        });
        self.memory_notify_when_done(rx, cx);
    }

    /// Opens the form for a new memory (None) or an existing one.
    fn memory_edit(&mut self, entry: Option<&Value>, window: &mut Window, cx: &mut Context<Self>) {
        let i = inputs(window, cx);
        let (id, title, body, kind) = match entry {
            Some(e) => (str_of(e, "id"), str_of(e, "title"), str_of(e, "body"), str_of(e, "kind")),
            None => (String::new(), String::new(), String::new(), "preference".into()),
        };
        i.title.update(cx, |s, cx| {
            s.set_value(title, window, cx);
            s.focus(window, cx);
        });
        i.body.update(cx, |s, cx| s.set_value(body, window, cx));
        with(|s| {
            s.editing = Some(id);
            s.kind = if kind.is_empty() { "fact".into() } else { kind };
            s.form_error = None;
            s.saving = false;
        });
        cx.notify();
    }

    fn memory_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let i = inputs(window, cx);
        let title = i.title.read(cx).value().trim().to_string();
        let body = i.body.read(cx).value().trim().to_string();
        let Some((id, kind)) = with(|s| if s.saving { None } else { s.editing.clone().map(|id| (id, s.kind.clone())) }) else { return };
        if title.is_empty() && body.is_empty() {
            return;
        }
        let title = if title.is_empty() { body.chars().take(80).collect() } else { title };
        with(|s| s.saving = true);
        cx.notify();
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let r = if id.is_empty() {
                api.post("/api/memory", json!({ "title": title, "body": body, "kind": kind })).await
            } else {
                api.put("/api/memory", json!({ "id": id, "title": title, "body": body, "kind": kind })).await
            };
            with(|s| {
                s.saving = false;
                match r.ok().and_then(|v| v.get("entry").cloned()) {
                    Some(entry) => {
                        let list = s.entries.get_or_insert_with(Vec::new);
                        match list.iter_mut().find(|e| !id.is_empty() && str_of(e, "id") == id) {
                            Some(slot) => *slot = entry,
                            None => list.insert(0, entry),
                        }
                        s.editing = None;
                    }
                    None => s.form_error = Some("Couldn't save it. Try again.".into()),
                }
            });
            let _ = tx.send(()).await;
        });
        self.memory_notify_when_done(rx, cx);
    }

    /// Forgets one memory, or every memory when `id` is None.
    fn memory_forget(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let path = match &id {
                Some(id) => format!("/api/memory?id={}", crate::api::urlencode(id)),
                None => "/api/memory".to_string(),
            };
            let ok = api.delete(&path).await.is_ok();
            with(|s| {
                if !ok {
                    s.error = Some(if id.is_some() { "Couldn't forget that memory. Try again." } else { "Couldn't forget your memories. Try again." }.into());
                    return;
                }
                s.error = None;
                match &id {
                    Some(id) => {
                        if let Some(list) = s.entries.as_mut() {
                            list.retain(|e| str_of(e, "id") != *id);
                        }
                    }
                    None => {
                        s.entries = Some(Vec::new());
                        s.editing = None;
                    }
                }
            });
            let _ = tx.send(()).await;
        });
        self.memory_notify_when_done(rx, cx);
    }

    fn memory_form(&self, i: &Inputs, kind: &str, saving: bool, error: Option<String>, is_new: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut kinds = div().flex().flex_row().flex_wrap().gap(px(6.));
        for (id, label) in KINDS {
            kinds = kinds.child(widgets::button(
                SharedString::from(format!("memory_kind_{id}")),
                label,
                if kind == id { BtnKind::Primary } else { BtnKind::Secondary },
                &p,
                false,
                cx,
                move |_this, _w, cx| {
                    with(|s| s.kind = id.to_string());
                    cx.notify();
                },
            ));
        }
        let mut actions = div().flex().flex_row().items_center().justify_end().gap(px(8.)).w_full();
        if let Some(e) = error {
            actions = actions.child(div().mr_auto().text_size(px(11.5)).text_color(p.error).child(e));
        }
        actions = actions
            .child(widgets::button("memory_cancel", "Cancel", BtnKind::Ghost, &p, false, cx, |_this, _w, cx| {
                with(|s| s.editing = None);
                cx.notify();
            }))
            .child(widgets::button(
                "memory_save",
                if saving { "Saving…" } else if is_new { "Add" } else { "Save" },
                BtnKind::Primary,
                &p,
                saving,
                cx,
                |this, window, cx| this.memory_save(window, cx),
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w_full()
            .py(px(14.))
            .child(widgets::input_box(&p, &i.title))
            .child(kinds)
            .child(widgets::textarea_box(&p, &i.body, true))
            .child(actions)
            .into_any_element()
    }

    fn memory_row(&self, e: &Value, this_year: i32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = str_of(e, "id");
        let title = str_of(e, "title");
        let prev = preview(&str_of(e, "body"));
        let meta = [source_label(&str_of(e, "source")), date_label(&str_of(e, "updated"), this_year)]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let mut text = div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(div().min_w_0().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).whitespace_nowrap().text_ellipsis().child(title.clone()))
                    .child(badge(&p, &kind_label(&str_of(e, "kind")), Tone::Neutral)),
            );
        if !prev.is_empty() && prev != title {
            text = text.child(muted(&p, prev).line_clamp(2));
        }
        if !meta.is_empty() {
            text = text.child(div().text_size(px(11.5)).text_color(p.ink_muted).child(meta));
        }
        let entry = e.clone();
        let forget_id = id.clone();
        let mut actions = div().flex().flex_row().flex_none().items_center().gap(px(4.)).child(widgets::button(
            SharedString::from(format!("memory_edit_{id}")),
            "Edit",
            BtnKind::Ghost,
            &p,
            false,
            cx,
            move |this, window, cx| this.memory_edit(Some(&entry), window, cx),
        ));
        actions = actions.child(ask_button(format!("memory_forget_{id}"), "Forget", Confirm {
            title: "Forget this memory?".into(),
            body: "zWork deletes it from this computer for good.".into(),
            keep: "Keep memory".into(),
            confirm: "Forget it".into(),
            action: act(move |this, _, cx| {
                this.memory_forget(Some(forget_id.clone()), cx)
            }),
        }, &p, cx));
        div().flex().flex_row().items_start().gap(px(12.)).w_full().py(px(12.)).child(text).child(actions).into_any_element()
    }

    pub(super) fn settings_memory(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let i = inputs(window, cx);
        let (entries, folder, load_failed, editing, kind, saving, form_error, error) = {
            let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            (g.entries.clone(), g.folder.clone(), g.load_failed, g.editing.clone(), g.kind.clone(), g.saving, g.form_error.clone(), g.error.clone())
        };
        let on = self.settings.get("memory_enabled").and_then(Value::as_bool).unwrap_or(true);
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Memory",
                "What zWork remembers between chats: how you like things done, the people you work with, and what you've decided. It's kept on this computer, and goes to the AI model you use when it helps with an answer.",
            ))
            .child(group(
                &p,
                "Remembering",
                None,
                settings_card(&p).child(self.settings_toggle_row(
                    "memory_switch",
                    "Remember things between chats",
                    if on {
                        "After each reply, zWork notes anything worth keeping. You can also say \u{201c}remember that…\u{201d} in a chat."
                    } else {
                        "Off. zWork won't save anything new or use what it saved. Your saved memories stay below until you delete them."
                    },
                    "memory_enabled",
                    on,
                    cx,
                )),
            ));

        let Some(list) = entries else {
            if load_failed {
                col = col.child(error_line(&p, "Couldn't load your memories. Check that zWork is running, then try again.".into())).child(
                    div().child(widgets::button("memory_retry", "Try again", BtnKind::Secondary, &p, false, cx, |this, _w, cx| this.memory_open(cx))),
                );
            } else {
                col = col.child(muted(&p, "Loading…"));
            }
            return col.into_any_element();
        };

        let this_year = chrono::Local::now().year();
        let count = list.len();
        let mut card = settings_card(&p);
        let adding = editing.as_deref() == Some("");
        if adding {
            card = card.child(self.memory_form(&i, &kind, saving, form_error.clone(), true, cx));
        } else {
            card = card.child(div().flex().flex_row().justify_end().w_full().pt(px(12.)).child(widgets::button(
                "memory_add",
                "Add memory",
                BtnKind::Secondary,
                &p,
                false,
                cx,
                |this, window, cx| this.memory_edit(None, window, cx),
            )));
        }
        if count > 6 {
            card = card.child(div().w_full().py(px(10.)).child(widgets::input_box(&p, &i.search)));
        }
        let q = i.search.read(cx).value().to_string();
        let shown: Vec<&Value> = list.iter().filter(|e| matches(e, &q)).collect();
        for (n, e) in shown.iter().enumerate() {
            if n > 0 || adding {
                card = card.child(divider(&p));
            }
            if editing.as_deref().is_some_and(|id| !id.is_empty() && id == str_of(e, "id")) {
                card = card.child(self.memory_form(&i, &kind, saving, form_error.clone(), false, cx));
            } else {
                card = card.child(self.memory_row(e, this_year, cx));
            }
        }
        if count == 0 && !adding {
            card = card.child(div().w_full().py(px(14.)).child(muted(&p, "Nothing remembered yet. Tell zWork \u{201c}remember that…\u{201d} in any chat, or add something yourself.")));
        } else if shown.is_empty() && !adding {
            card = card.child(div().w_full().py(px(14.)).child(muted(&p, format!("No memories match \u{201c}{}\u{201d}.", q.trim()))));
        }
        let hint = (count > 0).then(|| format!("{count} saved"));
        col = col.child(group(&p, "Saved memories", hint.as_deref(), card));
        if let Some(e) = error {
            col = col.child(error_line(&p, e));
        }

        let mut files = settings_card(&p);
        let show: AnyElement = if folder.is_empty() {
            div().into_any_element()
        } else {
            let f = folder.clone();
            widgets::button("memory_show_folder", "Show folder", BtnKind::Secondary, &p, false, cx, move |this, _w, cx| this.open_file(&f, true, cx))
        };
        files = files.child(self.setting_row(
            "Kept as notes on this computer",
            &format!("One text file per memory, in {folder}. Edits you make there show up here."),
            show,
        ));
        if count > 0 {
            let forget_all = div()
                .flex()
                .flex_row()
                .gap(px(6.))
                .child(ask_button("memory_forget_all", "Forget everything", Confirm {
                    title: "Forget everything?".into(),
                    body: "Every saved memory is deleted for good. Your chats stay.".into(),
                    keep: "Keep memories".into(),
                    confirm: "Forget everything".into(),
                    action: act(|this, _, cx| {
                        this.memory_forget(None, cx)
                    }),
                }, &p, cx))
                .into_any_element();
            files = files.child(divider(&p)).child(self.setting_row("Forget everything", "Deletes every saved memory. Your chats stay.", forget_all));
        }
        col.child(group(&p, "Your memory files", None, files)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn kinds_and_sources_read_like_the_web_app() {
        assert_eq!(kind_label("person"), "Person");
        assert_eq!(kind_label("habit"), "Habit");
        assert_eq!(kind_label(""), "Fact");
        assert_eq!(source_label("chat"), "From a chat");
        assert_eq!(source_label("mail"), "From mail");
        assert_eq!(source_label(""), "");
    }

    #[test]
    fn previews_drop_markdown_noise() {
        let body = "# Heading\n- [work] Likes short replies\n* See [[Anna]]\n\nplain";
        assert_eq!(preview(body), "Likes short replies See Anna plain");
    }

    #[test]
    fn dates_show_the_year_only_when_needed() {
        let iso = "2025-03-04T12:00:00Z";
        assert!(date_label(iso, 2025).starts_with("Mar"));
        assert!(!date_label(iso, 2025).contains("2025"));
        assert!(date_label(iso, 2026).ends_with("2025"));
        assert_eq!(date_label("nope", 2026), "");
    }

    #[test]
    fn search_looks_at_title_body_kind_and_tags() {
        let e = json!({ "title": "Coffee", "body": "Oat milk", "kind": "preference", "tags": ["morning"] });
        assert!(matches(&e, "oat"));
        assert!(matches(&e, "MORNING"));
        assert!(matches(&e, "  "));
        assert!(!matches(&e, "tea"));
    }
}
