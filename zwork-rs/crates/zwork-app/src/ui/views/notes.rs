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
        self.note_pending = Some(with(|s| s.opened(&id, stored)));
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
            let _ = api.delete(&format!("/api/notes/{id}")).await;
            if let Ok(list) = api.list_notes("").await {
                if let Some(arr) = list.get("notes").and_then(Value::as_array) {
                    let _ = tx.send(AppEvent::NotesLoaded(Ok(json!({ "notes": arr })))).await;
                }
            }
            let _ = tx.send(AppEvent::Toast("Note deleted".into())).await;
        });
        self.note_editing = None;
        cx.notify();
    }

    /// One note row in the Notes ListGroup: 32px icon tile, semibold title,
    /// excerpt/meta, trailing Meeting badge + time, hover trash with inline
    /// confirm. Clicking the title/meta opens the note editor page.
    fn note_list_row(&self, n: &Value, last: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(n, "id");
        let raw_title = s(n, "title");
        let title = if raw_title.trim().is_empty() { "Untitled note".to_string() } else { raw_title };
        let excerpt = pick_str(n, &["excerpt", "preview"]).unwrap_or_default();
        let meeting = n.get("meeting").filter(|m| !m.is_null());
        let is_meeting = meeting.is_some();
        let meta = if !excerpt.is_empty() {
            excerpt
        } else if let Some(m) = meeting {
            let label = meeting_label(m);
            if label.is_empty() { "Meeting".to_string() } else { label }
        } else {
            "Empty".to_string()
        };
        let updated = n.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
        let confirming = ui_expanded(&format!("note_del_confirm_{id}"));
        let choose = id.clone();
        let row_base = p.paper_raised;
        let row_hover = p.paper_raised.blend(p.overlay_hover);
        hover_bg(format!("note_row_{id}"), row_base, row_hover, cx, move |el, cx| {
            let mut el = el
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .w_full()
                .px(px(14.))
                .py(px(10.))
                .when(!last, |d| d.border_b_1().border_color(p.line_soft));
            let tile = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(32.))
                .rounded(px(9.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .child(widgets::icon(
                    if is_meeting { IconName::CalendarDays } else { IconName::NotebookPen },
                    p.ink_muted,
                    16.,
                ));
            let open_id = choose.clone();
            let confirm_off = format!("note_del_confirm_{open_id}");
            let body = div()
                .id(SharedString::from(format!("note_open_{open_id}")))
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(1.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    ui_set_expanded(&confirm_off, false);
                    this.load_note(&open_id);
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(title.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.ink_muted)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(meta.clone()),
                );
            el = el.child(tile).child(body);
            if confirming {
                let del_id = choose.clone();
                let yes_key = format!("note_del_confirm_{choose}");
                el = el.child(vbtn(
                    format!("note_del_yes_{choose}"),
                    None,
                    "Confirm delete",
                    VBtn::Danger,
                    false,
                    &p,
                    cx,
                    move |this, _w, cx| {
                        ui_set_expanded(&yes_key, false);
                        hover_reset(&format!("note_row_{del_id}"));
                        this.delete_note(&del_id, cx);
                    },
                ));
                let cancel_key = format!("note_del_confirm_{choose}");
                el = el.child(vbtn(
                    format!("note_del_cancel_{choose}"),
                    None,
                    "Cancel",
                    VBtn::Ghost,
                    false,
                    &p,
                    cx,
                    move |_this, _w, cx| {
                        ui_set_expanded(&cancel_key, false);
                        cx.notify();
                    },
                ));
            } else {
                let ask_id = choose.clone();
                el = el
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .when(is_meeting, |d| d.child(badge(&p, "Meeting", Tone::Neutral)))
                            .child(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child(rel_time(updated))),
                    )
                    .child(row_icon_btn(
                        format!("note_del_{choose}"),
                        IconName::Trash,
                        &p,
                        cx,
                        move |_this, _w, cx| {
                            ui_set_expanded(&format!("note_del_confirm_{ask_id}"), true);
                            cx.notify();
                        },
                    ));
            }
            el
        })
    }

    pub(crate) fn render_notes(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // Editor is its own page (upstream NotesPage: list page -> editor page).
        if let Some(id) = self.note_editing.clone() {
            return self.render_note_editor(&id, window, cx);
        }

        let search_input = cached_search_input(0, "Search notes", window, cx);
        let query = search_input.read(cx).value().trim().to_lowercase();
        let filtered: Vec<&Value> = self
            .notes
            .iter()
            .filter(|n| {
                if query.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {}",
                    s(n, "title").to_lowercase(),
                    pick_str(n, &["excerpt", "preview"]).unwrap_or_default().to_lowercase()
                );
                hay.contains(&query)
            })
            .collect();

        let actions = vbtn(
            "note_new",
            Some(IconName::Plus),
            "New note",
            VBtn::Primary,
            false,
            &p,
            cx,
            |this, window, cx| this.new_note(window, cx),
        );
        let toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .child(div().w(px(260.)).child(widgets::input_box(&p, &search_input)))
            .into_any_element();

        let content: AnyElement = if !self.notes_loaded && self.notes.is_empty() {
            div()
                .w_full()
                .py(px(40.))
                .flex()
                .justify_center()
                .child(div().text_size(px(12.5)).text_color(p.ink_faint).child("Loading…"))
                .into_any_element()
        } else if filtered.is_empty() {
            let is_search = !query.is_empty();
            let empty_action = if is_search {
                None
            } else {
                Some(vbtn(
                    "notes_empty_new",
                    Some(IconName::Plus),
                    "New note",
                    VBtn::Secondary,
                    false,
                    &p,
                    cx,
                    |this, window, cx| this.new_note(window, cx),
                ))
            };
            self.empty_state(
                IconName::NotebookPen,
                if is_search { "No notes match that search" } else { "No notes yet" },
                if is_search {
                    ""
                } else {
                    "Take notes from a meeting on Home, or start one here. zWork reads them when a person or a topic comes up again."
                },
                empty_action,
            )
        } else {
            let total = filtered.len();
            let mut card = div()
                .flex()
                .flex_col()
                .w_full()
                .rounded(px(16.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_raised)
                .overflow_hidden();
            for (i, n) in filtered.iter().enumerate() {
                card = card.child(self.note_list_row(n, i + 1 == total, cx));
            }
            card.into_any_element()
        };

        self.page_shell_full(
            "notes_scroll",
            "Notes",
            "Meeting notes and anything else you want zWork to remember. They stay on this computer.",
            Some(actions),
            Some(toolbar),
            content,
        )
    }

    /// Editor page: back row (All notes · status · Delete), then the
    /// document card with a borderless title field, metadata row, hairline and
    /// the Markdown body editor.
    fn render_note_editor(&self, id: &str, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            if !title.is_empty() {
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
            parts.join(" · ")
        } else if updated > 0 {
            format!("Last edited {}", rel_time(updated))
        } else {
            String::new()
        };

        let mut back_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .w_full()
            .mb(px(12.));
        back_row = back_row.child(vbtn(
            "note_back",
            Some(IconName::ArrowLeft),
            "All notes",
            VBtn::Ghost,
            false,
            &p,
            cx,
            |this, _w, cx| {
                this.notes_save_now(cx);
                this.note_editing = None;
                this.note_pending = None;
                ui_set_expanded("note_del_confirm", false);
                cx.notify();
            },
        ));
        back_row = back_row.child(div().flex_1());
        back_row = back_row.child(
            div()
                .flex_none()
                .text_size(px(11.5))
                .text_color(p.ink_muted)
                .child(notes::status(id)),
        );
        let del_id = id.to_string();
        back_row = back_row.children(confirm_delete_button(
            "note_delete".into(),
            "note_del_confirm".into(),
            "Delete note",
            &p,
            cx,
            move |this, _w, cx| {
                let key = format!("note_row_{del_id}");
                hover_reset(&key);
                this.delete_note(&del_id, cx);
            },
        ));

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
        card = card.child(div().w_full().child(
            gpui_kit::component::input::Input::new(&self.note_title_input)
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .cleanable(false),
        ));
        if !meta.is_empty() {
            card = card.child(
                div()
                    .mt(px(4.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .w_full()
                    .child(widgets::icon(IconName::CalendarDays, p.ink_muted, 14.))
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
                        .child(gpui_kit::component::input::Textarea::new(&self.note_editor).bordered(false).h(px(400.))),
                ),
        );

        let content = div().flex().flex_col().w_full().child(back_row).child(card);
        self.page_shell_full("note_editor_scroll", "Notes", "", None, None, content.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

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
