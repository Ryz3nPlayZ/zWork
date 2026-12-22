//! Saving notes: they save by themselves shortly after typing stops, and text
//! that couldn't be saved is kept and tried again, also after a restart.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;
use serde_json::{json, Value};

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
