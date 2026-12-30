//! Saving notes: they save by themselves shortly after typing stops, and text
//! that couldn't be saved is kept and tried again, also after a restart.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::input::InputEvent;
use serde_json::{json, Value};

use super::*;
use crate::api::Api;
use crate::app::{AppEvent, Root};
use crate::model::s;
use crate::runtime::runtime;
use crate::ui::page::{quoted, Confirm};

const AFTER_TYPING: Duration = Duration::from_millis(800);
const TRY_AGAIN: Duration = Duration::from_secs(5);

/// Title and body.
type Text = (String, String);

#[derive(Default)]
struct Saver {
    /// The open note as it is on disk.
    on_disk: Option<(String, Text)>,
    /// Text that isn't on disk yet, by note.
    unsaved: BTreeMap<String, Text>,
    /// The save that is under way. One at a time, so an older text can't land last.
    sending: Option<(String, Text)>,
    failed: bool,
}

impl Saver {
    /// A note was fetched: the text to show, which is ours when it never got saved.
    fn opened(&mut self, id: &str, stored: Text) -> Text {
        self.on_disk = Some((id.to_string(), stored.clone()));
        self.unsaved.get(id).cloned().unwrap_or(stored)
    }

    /// The open note's boxes changed. False when there is nothing to save.
    fn typed(&mut self, id: &str, text: Text) -> bool {
        let same = self.on_disk.as_ref().is_some_and(|(open, disk)| open == id && *disk == text);
        if same && self.sending.is_none() && !self.unsaved.contains_key(id) {
            return false;
        }
        self.unsaved.insert(id.to_string(), text);
        true
    }

    fn next(&mut self) -> Option<(String, Text)> {
        if self.sending.is_some() {
            return None;
        }
        self.sending = self.unsaved.iter().next().map(|(id, text)| (id.clone(), text.clone()));
        self.sending.clone()
    }

    /// The save ended: `Some(id)` is the note it is in now, `None` means it failed.
    fn done(&mut self, saved_as: Option<String>) {
        let Some((id, text)) = self.sending.take() else { return };
        self.failed = saved_as.is_none();
        let Some(new_id) = saved_as else { return };
        if self.unsaved.get(&id) == Some(&text) {
            self.unsaved.remove(&id);
        } else if let Some(newer) = self.unsaved.remove(&id) {
            self.unsaved.insert(new_id.clone(), newer);
        }
        if self.on_disk.as_ref().is_some_and(|(open, _)| *open == id) {
            self.on_disk = Some((new_id, text));
        }
    }

    fn status(&self, id: &str) -> &'static str {
        match (self.unsaved.contains_key(id), self.failed) {
            (false, _) => "Saved",
            (true, false) => "Saving…",
            (true, true) => "Couldn't save. Trying again…",
        }
    }
}

thread_local! {
    static SAVER: RefCell<Saver> = RefCell::default();
    static TIMER: RefCell<Option<Task<()>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Saver) -> R) -> R {
    SAVER.with_borrow_mut(f)
}

/// Saves one note and answers the id it is stored under. A note that was
/// deleted meanwhile comes back as a new one, so the text is never dropped.
async fn put(api: &Api, id: &str, (title, body): &Text) -> Option<String> {
    let title = if title.trim().is_empty() { "Untitled note" } else { title.trim() };
    let note = json!({ "title": title, "body": body });
    let mut v = api.put(&format!("/api/notes/{id}"), note.clone()).await.ok()?;
    if s(&v, "error") == "No such note" {
        v = api.post("/api/notes", note).await.ok()?;
    }
    (v.get("ok").and_then(Value::as_bool) == Some(true)).then(|| v["note"]["id"].as_str().unwrap_or(id).to_string())
}

pub(crate) fn status(id: &str) -> &'static str {
    with(|s| s.status(id))
}

/// The note is being deleted: its text must not bring it back.
pub(crate) fn forget(id: &str) {
    with(|s| s.unsaved.remove(id));
}

impl Root {
    fn unsaved_notes_file(&self) -> PathBuf {
        self.backend.paths().data_dir.join("unsaved-notes.json")
    }

    /// Text left over from last time, when even the save on quit failed.
    pub(crate) fn notes_restore_unsaved(&mut self, cx: &mut Context<Self>) {
        let kept: BTreeMap<String, Text> =
            std::fs::read(self.unsaved_notes_file()).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        with(|s| {
            for (id, text) in kept {
                s.unsaved.entry(id).or_insert(text);
            }
        });
        self.notes_save_now(cx);
    }

    /// Shows a fetched note in the editor.
    pub(crate) fn note_show(&mut self, id: String, stored: Text, cx: &mut Context<Self>) {
        self.notes_save_now(cx);
        // Like the web app: a note with text opens formatted, an empty one ready to type
        // (judged by what's shown, which can be text that wasn't saved yet).
        let shown = with(|s| s.opened(&id, stored));
        self.note_preview = !shown.1.trim().is_empty();
        self.note_pending = Some(shown);
        self.note_editing = Some(id);
    }

    pub(crate) fn on_note_input<T: 'static>(this: &mut Root, _e: Entity<T>, ev: &InputEvent, cx: &mut Context<Root>) {
        if !matches!(ev, InputEvent::Change) {
            return;
        }
        // A note that is about to be shown isn't in the boxes yet.
        let Some(id) = this.note_editing.clone().filter(|_| this.note_pending.is_none()) else { return };
        let text = (this.note_title_input.read(cx).value().to_string(), this.note_editor.read(cx).value().to_string());
        if with(|s| s.typed(&id, text)) {
            this.notes_save_after(AFTER_TYPING, cx);
        }
        cx.notify();
    }

    fn notes_save_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |root, cx| root.notes_save_now(cx));
        });
        TIMER.set(Some(task));
    }

    pub(crate) fn notes_save_now(&mut self, cx: &mut Context<Self>) {
        if let Some((id, text)) = with(Saver::next) {
            let (api, tx) = (self.api.clone(), self.tx.clone());
            runtime().spawn(async move {
                let saved_as = put(&api, &id, &text).await;
                let _ = tx.send(AppEvent::NoteSaved { id, saved_as }).await;
            });
        }
        cx.notify();
    }

    pub(crate) fn note_saved(&mut self, id: String, saved_as: Option<String>, cx: &mut Context<Self>) {
        with(|s| s.done(saved_as.clone()));
        let left = with(|s| !s.unsaved.is_empty());
        match saved_as {
            None => self.notes_save_after(TRY_AGAIN, cx),
            Some(new_id) => {
                if self.note_editing.as_deref() == Some(id.as_str()) {
                    self.note_editing = Some(new_id);
                }
                if left {
                    self.notes_save_now(cx);
                } else {
                    let _ = std::fs::remove_file(self.unsaved_notes_file());
                }
                self.refresh_notes();
            }
        }
        cx.notify();
    }

    /// Last chance on quit: save what is left, or keep it in a file for next time.
    pub(crate) fn notes_save_on_quit(&mut self) {
        let mut left = with(|s| std::mem::take(&mut s.unsaved));
        if left.is_empty() {
            return;
        }
        let api = self.api.clone();
        runtime().block_on(async {
            let _ = tokio::time::timeout(Duration::from_secs(2), async {
                for (id, text) in left.clone() {
                    if put(&api, &id, &text).await.is_some() {
                        left.remove(&id);
                    }
                }
            })
            .await;
        });
        if !left.is_empty() {
            let _ = std::fs::write(self.unsaved_notes_file(), serde_json::to_vec(&left).unwrap_or_default());
        }
    }
}

impl Root {
    fn load_note(&self, id: &str) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        let id = id.to_string();
        runtime().spawn(async move {
            let result = api.get(&format!("/api/notes/{id}")).await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::NoteLoaded { id, result }).await;
        });
    }

    fn refresh_notes(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api.list_notes("").await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::NotesLoaded(r)).await;
        });
    }

    fn new_note(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        let api2 = self.api.clone();
        runtime().spawn(async move {
            match api.post("/api/notes", json!({ "title": "Untitled note", "body": "" })).await {
                Ok(v) => {
                    let note_id = v.get("note").and_then(|n| n.get("id")).and_then(Value::as_str).unwrap_or("").to_string();
                    if !note_id.is_empty() {
                        let result = api2.get(&format!("/api/notes/{note_id}")).await.map_err(|e| api_error_text(&e));
                        let _ = tx.send(AppEvent::NoteLoaded { id: note_id, result }).await;
                    }
                    if let Ok(list) = api2.list_notes("").await {
                        if let Some(arr) = list.get("notes").and_then(Value::as_array) {
                            let _ = tx.send(AppEvent::NotesLoaded(Ok(json!({ "notes": arr })))).await;
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                }
            }
        });
        cx.notify();
    }

    fn delete_note(&mut self, id: &str, cx: &mut Context<Self>) {
        notes::forget(id);
        let api = self.api.clone();
        let tx = self.tx.clone();
        let id = id.to_string();
        runtime().spawn(async move {
            if let Err(e) = api.delete(&format!("/api/notes/{id}")).await {
                let _ = tx.send(AppEvent::Toast(format!("That note wasn't deleted. {}", api_error_text(&e)))).await;
            }
            if let Ok(list) = api.list_notes("").await {
                if let Some(arr) = list.get("notes").and_then(Value::as_array) {
                    let _ = tx.send(AppEvent::NotesLoaded(Ok(json!({ "notes": arr })))).await;
                }
            }
        });
        self.note_editing = None;
        cx.notify();
    }

    fn ask_delete_note(&mut self, id: String, title: &str, cx: &mut Context<Self>) {
        let question = Confirm {
            title: format!("Delete {}?", quoted(title)).into(),
            body: "It's removed from this computer for good.".into(),
            keep: "Keep note".into(),
            confirm: "Delete note".into(),
            action: page::act(move |this, _, cx| this.delete_note(&id, cx)),
        };
        self.ask(question, cx);
    }

    fn note_menu(&self, id: &str, title: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (note, name) = (id.to_string(), title.to_string());
        let delete = page::danger_item("Delete note…", IconName::Trash, move |this, _, cx| this.ask_delete_note(note.clone(), &name, cx));
        page::row_menu(format!("note_more_{id}"), format!("More for {title}"), vec![delete], &self.palette, window, cx)
    }

    fn note_row(&self, n: &Value, window: &mut Window, cx: &mut Context<Self>) -> page::Row {
        let p = self.palette;
        let id = s(n, "id");
        let title = note_title(n);
        let updated = n.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
        let meeting = n.get("meeting").filter(|m| !m.is_null());
        let text = pick_str(n, &["excerpt", "preview"]).unwrap_or_default();
        let preview = Some(first_line(&text)).filter(|t| !t.is_empty()).or_else(|| meeting.map(meeting_label)).unwrap_or_default();
        let (open, note, name) = (id.clone(), id.clone(), title.clone());
        // As in React: a trash button on hover, which asks first.
        let delete = page::row_icon(format!("note_del_{id}"), IconName::Trash, "Delete note", format!("note_{id}"), &p, window, cx, move |this, _, cx| this.ask_delete_note(note.clone(), &name, cx));
        let mut row = page::list_row(format!("note_{id}"), title)
            .leading(icon_tile(&p, if meeting.is_some() { IconName::CalendarDays } else { IconName::NotebookPen }, Tone::Neutral, false))
            .second(if preview.is_empty() { "Empty".to_string() } else { preview })
            .hover_action(delete)
            .open(move |this, _, _| this.load_note(&open));
        if meeting.is_some() {
            row = row.trailing(badge(&p, "Meeting", Tone::Neutral));
        }
        if updated > 0 {
            row = row.trailing(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child(page::time_ago_short(updated)));
        }
        row
    }

    pub(crate) fn render_notes(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        if let Some(id) = self.note_editing.clone() {
            return self.render_note_editor(&id, window, cx);
        }
        let input = cached_search_input(0, "Search notes", window, cx);
        let query = input.read(cx).value().trim().to_string();
        let wanted = query.to_lowercase();
        let found: Vec<&Value> = self
            .notes
            .iter()
            .filter(|n| {
                let text = pick_str(n, &["excerpt", "preview"]).unwrap_or_default();
                format!("{} {text}", s(n, "title")).to_lowercase().contains(&wanted)
            })
            .collect();

        let content = if self.notes.is_empty() && self.notes_failed {
            page::error_note("notes_retry", "zWork couldn't load your notes. They're still on this computer.", &p, window, cx, |this, _, cx| {
                this.notes_failed = false;
                this.notes_loaded = false;
                this.refresh_notes();
                cx.notify();
            })
        } else if self.notes.is_empty() && !self.notes_loaded {
            page::loading_row("notes_loading", "Loading your notes…", &p)
        } else if self.notes.is_empty() {
            let new = page::button("notes_empty_new", "New note", page::Kind::Secondary).icon(IconName::Plus).on(&p, window, cx, |this, w, cx| this.new_note(w, cx));
            self.page_empty(IconName::NotebookPen, "No notes yet", "Take notes from a meeting on Home, or start one here. zWork reads them when a person or a topic comes up again.", Some(new))
        } else if found.is_empty() {
            page::no_match("notes_clear", &query, &input, &p, window, cx)
        } else {
            let rows = found.into_iter().map(|n| self.note_row(n, window, cx)).collect();
            page::list_group(rows, &p, window, cx)
        };

        // React always shows it, above the list.
        let search = self.notes_loaded.then(|| page::search_field("notes_search", &input, "Search notes", &p, window, cx));
        let new = page::button("note_new", "New note", page::Kind::Primary).icon(IconName::Plus).on(&p, window, cx, |this, w, cx| this.new_note(w, cx));
        page::page_shell("notes_scroll", "Notes", "Meeting notes and anything else you want zWork to remember. They're kept on this computer.")
            .search(search)
            .action(new)
            .body(self, content, window, cx)
    }

    /// One open note: the way back, whether it is saved and the menu, then the note itself.
    fn render_note_editor(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // Listen to the title/body inputs once so typing saves the note.
        let need_observe = VIEW_UI.with(|u| {
            let mut b = u.borrow_mut();
            if b.note_observed {
                false
            } else {
                b.note_observed = true;
                true
            }
        });
        if need_observe {
            cx.subscribe(&self.note_title_input, Root::on_note_input).detach();
            cx.subscribe(&self.note_editor, Root::on_note_input).detach();
        }

        let summary = self.notes.iter().find(|n| s(n, "id") == id).cloned();
        let meeting = summary
            .as_ref()
            .and_then(|n| n.get("meeting"))
            .filter(|m| !m.is_null())
            .cloned();
        let updated = summary
            .as_ref()
            .and_then(|n| n.get("updated_at").and_then(Value::as_i64))
            .unwrap_or(0);
        let meta = if let Some(m) = &meeting {
            let mut parts: Vec<String> = Vec::new();
            let title = pick_str(m, &["title"]).unwrap_or_default();
            // Usually the note has the same name.
            if !title.is_empty() && summary.as_ref().is_none_or(|n| note_title(n) != title) {
                parts.push(title);
            }
            let when = meeting_label(m);
            if !when.is_empty() {
                parts.push(when);
            }
            let attendees: Vec<String> = m
                .get("attendees")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            if !attendees.is_empty() {
                parts.push(attendees.join(", "));
            }
            parts.join(", ")
        } else if updated > 0 {
            edited_label(updated)
        } else {
            String::new()
        };

        // Document card: borderless 18px title input, metadata row, hairline, body.
        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .px(px(20.))
            .py(px(16.));
        // The text boxes have their own 10px inside; pull it back in line with the rest.
        // The kit's fixed 1.25rem line is shorter than 18px text: it cut off "p" and "g".
        card = card.child(div().mx(px(-10.)).text_size(px(18.)).child(Styled::h(
            Styled::line_height(gpui_kit::component::input::Input::new(&self.note_title_input), px(26.))
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .aria_label("Title")
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .cleanable(false),
            px(34.),
        )));
        if !meta.is_empty() {
            card = card.child(
                div()
                    .mt(px(4.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .w_full()
                    .child(widgets::icon(if meeting.is_some() { IconName::CalendarDays } else { IconName::Clock }, p.ink_muted, 14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(p.ink_muted)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(meta),
                    ),
            );
        }
        card = card.child(
            div()
                .mt(px(12.))
                .pt(px(12.))
                .border_t_1()
                .border_color(p.line)
                .w_full()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .min_h(px(380.))
                        .mx(px(-10.))
                        // Tab indents in here, so Escape is the keyboard's way out.
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                            if ev.keystroke.key == "escape" {
                                window.focus(&this.focus_handle, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .when(!self.note_preview, |d| {
                            d.child(gpui_kit::component::input::Textarea::new(&self.note_editor).appearance(false).bordered(false).h(px(400.)))
                        })
                        .when(self.note_preview, |d| {
                            let body = self.note_editor.read(cx).value().to_string();
                            d.px(px(10.)).child(if body.trim().is_empty() {
                                div().text_size(px(13.)).text_color(p.ink_muted).child("Nothing written yet.").into_any_element()
                            } else {
                                crate::ui::markdown_view::render_markdown(&body, &p, "note_preview_md", None, window, cx)
                            })
                        }),
                ),
        );

        let title = summary.as_ref().map(note_title).unwrap_or_else(|| "this note".into());
        let menu = self.note_menu(id, &title, window, cx);
        page::page_shell("note_editor_scroll", "", "")
            .back("All notes", page::act(|this, _, cx| {
                this.notes_save_now(cx);
                this.note_editing = None;
                this.note_pending = None;
                cx.notify();
            }))
            .action(page::row_note(&p, status(id)).into_any_element())
            .action(if self.note_preview {
                page::button("note_edit", "Edit", page::Kind::Secondary).icon(IconName::PenLine).small().on(&p, window, cx, |this, window, cx| {
                    this.note_preview = false;
                    this.note_editor.update(cx, |state, cx| state.focus(window, cx));
                    cx.notify();
                })
            } else {
                page::button("note_preview", "Preview", page::Kind::Secondary).icon(IconName::Eye).small().on(&p, window, cx, |this, window, cx| {
                    this.note_preview = true;
                    // The text box leaves the screen; don't leave the keyboard in it.
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                })
            })
            .action(menu)
            .body(self, card, window, cx)
    }
}

fn note_title(n: &Value) -> String {
    Some(s(n, "title").trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Untitled note".into())
}

/// The first line with words in it, without the Markdown marks.
fn first_line(text: &str) -> String {
    text.lines()
        .map(|line| {
            let line = line.trim().trim_start_matches(['#', '>', '-', '*', '+', ' ']);
            let line = line.strip_prefix("[ ] ").or_else(|| line.strip_prefix("[x] ")).unwrap_or(line);
            line.replace("**", "").replace("__", "").replace('`', "").trim().to_string()
        })
        .find(|line| line.chars().any(char::is_alphanumeric))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

#[test]
    fn a_preview_is_the_first_real_line_without_marks() {
        assert_eq!(first_line("\n---\n## **Flights** and `hotel`\nMore"), "Flights and hotel");
        assert_eq!(first_line("- [ ] Call Ana"), "Call Ana");
        assert_eq!(first_line("3 * 4 = 12"), "3 * 4 = 12");
        assert_eq!(first_line("\n***\n"), "");
    }

        fn t(body: &str) -> Text {
        ("Trip".into(), body.into())
    }

    #[test]
    fn a_failed_save_never_says_saved_and_keeps_the_text() {
        let mut s = Saver::default();
        assert_eq!(s.opened("n1", t("a")), t("a"));
        assert!(!s.typed("n1", t("a")), "showing a note isn't a change");
        assert_eq!(s.status("n1"), "Saved");
        assert!(s.typed("n1", t("ab")));
        assert_eq!(s.status("n1"), "Saving…");
        assert_eq!(s.next(), Some(("n1".into(), t("ab"))));
        s.done(None);
        assert_eq!(s.status("n1"), "Couldn't save. Trying again…");
        // Leaving the note and opening it again shows what was typed, not the old text.
        s.opened("n2", t("other"));
        assert_eq!(s.opened("n1", t("a")), t("ab"));
        s.next();
        s.done(Some("n1".into()));
        assert_eq!((s.status("n1"), s.next()), ("Saved", None));
    }

    #[test]
    fn typing_during_a_save_is_saved_after_it() {
        let mut s = Saver::default();
        s.opened("n1", t("a"));
        s.typed("n1", t("ab"));
        s.next();
        // Back to the first text while "ab" is on its way: that still has to be saved.
        assert!(s.typed("n1", t("a")));
        assert_eq!(s.next(), None, "one save at a time");
        s.done(Some("n1".into()));
        assert_eq!(s.next(), Some(("n1".into(), t("a"))));
    }

    #[test]
    fn a_note_deleted_elsewhere_continues_under_its_new_id() {
        let mut s = Saver::default();
        s.opened("old", t("a"));
        s.typed("old", t("ab"));
        s.next();
        s.typed("old", t("abc"));
        s.done(Some("new".into()));
        assert_eq!(s.next(), Some(("new".into(), t("abc"))));
    }
}

/// "Edited 5 min ago" in words, from the sidebar's short "5m".
fn edited_label(ts: i64) -> String {
    let short = rel_time(ts);
    let (n, unit) = short.split_at(short.len().saturating_sub(1));
    let plural = |word: &str| if n == "1" { word.to_string() } else { format!("{word}s") };
    match (n.parse::<u64>().is_ok(), unit) {
        _ if short == "now" => "Edited just now".into(),
        (true, "m") => format!("Edited {n} min ago"),
        (true, "h") => format!("Edited {n} {} ago", plural("hour")),
        (true, "d") => format!("Edited {n} {} ago", plural("day")),
        _ => format!("Edited {short}"),
    }
}

#[cfg(test)]
mod edited_tests {
    use super::edited_label;
    use core::prelude::v1::test;

    #[test]
    fn edit_times_read_as_words() {
        let ago = |secs: i64| chrono::Utc::now().timestamp_millis() - secs * 1000;
        assert_eq!(edited_label(ago(5)), "Edited just now");
        assert_eq!(edited_label(ago(5 * 60)), "Edited 5 min ago");
        assert_eq!(edited_label(ago(3600)), "Edited 1 hour ago");
        assert_eq!(edited_label(ago(3 * 3600)), "Edited 3 hours ago");
        assert_eq!(edited_label(ago(2 * 86_400)), "Edited 2 days ago");
        assert!(edited_label(ago(30 * 86_400)).starts_with("Edited "));
    }
}
