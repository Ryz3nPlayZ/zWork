//! The Edit project dialog's side panels from the React `ProjectView`: the
//! project folder's files (open one, add more) and "What zWork remembers"
//! (the project's memory notes and history, read-only).
//!
//! State lives here, keyed by the project being edited, like `settings/computer.rs`.

use std::path::PathBuf;
use std::sync::Mutex;

use base64::Engine;

use super::*;

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

/// `fileSize` in ProjectView.tsx.
pub(crate) fn file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round())
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// One `POST /api/projects/{id}/files` item: the file as a data URL.
pub(crate) fn upload_item(name: &str, bytes: &[u8]) -> Value {
    let mime = crate::attach::mime_for(name);
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    json!({ "name": name, "mime": mime, "kind": "file", "data_url": format!("data:{mime};base64,{data}") })
}

/// The line under the list after an upload, as ProjectView words it.
pub(crate) fn upload_error(failed: &[String], picked: usize, request_failed: bool) -> Option<String> {
    if request_failed {
        return Some(if picked == 1 { "That file didn't upload. Try again." } else { "Those files didn't upload. Try again." }.into());
    }
    match failed {
        [] => None,
        [one] => Some(format!("\"{one}\" didn't upload. Try again.")),
        many => Some(format!("{} files didn't upload. Try again.", many.len())),
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Default)]
struct State {
    id: String,
    /// None while loading.
    files: Option<Vec<Value>>,
    folder_missing: bool,
    memory: String,
    timeline: String,
    uploading: bool,
    error: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    id: String::new(),
    files: None,
    folder_missing: false,
    memory: String::new(),
    timeline: String::new(),
    uploading: false,
    error: None,
});

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

async fn fetch_files(api: &crate::api::Api, id: &str) -> (Vec<Value>, bool) {
    match api.get(&format!("/api/projects/{id}/files")).await {
        Ok(v) => (
            v.get("files").and_then(Value::as_array).cloned().unwrap_or_default(),
            v.get("folder_missing").and_then(Value::as_bool).unwrap_or(false),
        ),
        Err(_) => (Vec::new(), false),
    }
}

impl Root {
    /// Re-render once a background task finishes.
    pub(super) fn notify_when_done(&self, rx: async_channel::Receiver<()>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            if rx.recv().await.is_ok() {
                let _ = this.update(cx, |_root, cx| cx.notify());
            }
        })
        .detach();
    }

    /// Loads the folder's files and the project's notes for the Edit project dialog.
    pub(crate) fn load_project_extras(&mut self, id: String, cx: &mut Context<Self>) {
        with(|s| *s = State { id: id.clone(), ..State::default() });
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let text = |v: Option<Value>| v.and_then(|v| v.get("content").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            let memory = text(api.get(&format!("/api/projects/{id}/memory")).await.ok());
            let timeline = text(api.get(&format!("/api/projects/{id}/timeline")).await.ok());
            let (files, missing) = fetch_files(&api, &id).await;
            with(|s| {
                if s.id == id {
                    s.memory = memory;
                    s.timeline = timeline;
                    s.files = Some(files);
                    s.folder_missing = missing;
                }
            });
            let _ = tx.send(()).await;
        });
        self.notify_when_done(rx, cx);
    }

    /// Picks files and copies them into the project's folder.
    fn add_project_files(&mut self, cx: &mut Context<Self>) {
        let id = with(|s| s.id.clone());
        if id.is_empty() || with(|s| s.uploading) {
            return;
        }
        let Some(picked) = rfd::FileDialog::new().set_title("Add files").pick_files() else { return };
        with(|s| {
            s.uploading = true;
            s.error = None;
        });
        cx.notify();
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let count = picked.len();
            let read = tokio::task::spawn_blocking(move || read_uploads(picked)).await.unwrap_or_default();
            let (items, mut failed) = read;
            let res = if items.is_empty() { Ok(Value::Null) } else { api.post(&format!("/api/projects/{id}/files"), json!({ "files": items })).await };
            let request_failed = res.is_err();
            if let Ok(v) = &res {
                failed.extend(v.get("failed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
            }
            let (files, missing) = fetch_files(&api, &id).await;
            with(|s| {
                if s.id == id {
                    s.files = Some(files);
                    s.folder_missing = missing;
                    s.uploading = false;
                    s.error = upload_error(&failed, count, request_failed);
                }
            });
            let _ = tx.send(()).await;
        });
        self.notify_when_done(rx, cx);
    }

    /// Folder files and remembered notes, under the Edit project form.
    pub(super) fn render_project_extras(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (files, missing, memory, timeline, uploading, error) = {
            let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if g.id != id {
                return div().into_any_element();
            }
            (g.files.clone(), g.folder_missing, g.memory.clone(), g.timeline.clone(), g.uploading, g.error.clone())
        };
        let label = |text: String| div().text_size(px(12.5)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(text);
        let note = |text: &'static str| div().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_muted).whitespace_normal().child(text);

        let count = files.as_ref().map_or(0, Vec::len);
        let mut head = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .child(label(if count > 0 { format!("Folder · {count}") } else { "Folder".into() }));
        if !missing {
            head = head.child(vbtn("project_add_files", Some(IconName::Plus), if uploading { "Adding…" } else { "Add files" }, VBtn::Ghost, uploading, &p, cx, |this, _w, cx| {
                this.add_project_files(cx)
            }));
        }
        let mut folder = div().flex().flex_col().gap(px(6.)).w_full().child(head);
        if missing {
            folder = folder.child(note(
                "zWork can't find this folder. It may have been moved, renamed or be on a drive that isn't connected. Until it's back, chats here save their work in zWork's own folder.",
            ));
        } else {
            match files {
                None => folder = folder.child(note("Loading…")),
                Some(list) if list.is_empty() => {
                    folder = folder.child(note("This folder is empty. Add files zWork should use, like PDFs, spreadsheets or documents. They're copied into the folder."))
                }
                Some(list) => {
                    let mut rows = div().id("project_files").flex().flex_col().w_full().max_h(px(180.)).overflow_y_scroll();
                    for (i, f) in list.iter().enumerate() {
                        let name = pick_str(f, &["display_name", "name"]).unwrap_or_default();
                        let path = s(f, "path");
                        let size = f.get("size").and_then(Value::as_u64).unwrap_or(0);
                        rows = rows.child(
                            div()
                                .id(SharedString::from(format!("project_file_{i}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .px(px(6.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(move |st| st.bg(p.overlay_hover))
                                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.open_file(&path, false, cx)))
                                .child(widgets::icon(IconName::FileText, p.ink_faint, 14.))
                                .child(div().flex_1().min_w(px(0.)).text_size(px(12.5)).text_color(p.ink).whitespace_nowrap().text_ellipsis().child(name))
                                .child(div().flex_none().text_size(px(11.)).text_color(p.ink_faint).child(file_size(size))),
                        );
                    }
                    folder = folder.child(rows);
                }
            }
        }
        if let Some(e) = error {
            folder = folder.child(div().text_size(px(12.)).text_color(p.error).child(e));
        }

        let mut col = div().flex().flex_col().gap(px(16.)).w_full().child(folder);
        // Only shown when there are notes; zWork reads them in every chat here.
        if !memory.trim().is_empty() || !timeline.trim().is_empty() {
            let mut notes = div().flex().flex_col().gap(px(6.)).w_full().child(label("What zWork remembers".into()));
            if !memory.trim().is_empty() {
                notes = notes.child(
                    div()
                        .id("project_memory")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .child(crate::ui::markdown_view::render_markdown(&memory, &p, "project_memory_md", None, window, cx)),
                );
            }
            if !timeline.trim().is_empty() {
                let open = ui_expanded("project_history");
                notes = notes.child(
                    div()
                        .id("project_history_toggle")
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .pt(px(6.))
                        .border_t_1()
                        .border_color(p.line)
                        .cursor_pointer()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink_muted)
                        .hover(move |st| st.text_color(p.ink))
                        .on_click(cx.listener(|_this, _ev: &ClickEvent, _w, cx| {
                            ui_toggle("project_history");
                            cx.notify();
                        }))
                        .child("History")
                        .child(widgets::icon(if open { IconName::ChevronUp } else { IconName::ChevronDown }, p.ink_muted, 14.)),
                );
                if open {
                    notes = notes.child(
                        div()
                            .id("project_timeline")
                            .max_h(px(200.))
                            .overflow_y_scroll()
                            .child(crate::ui::markdown_view::render_markdown(&timeline, &p, "project_timeline_md", None, window, cx)),
                    );
                }
            }
            col = col.child(notes);
        }
        col.into_any_element()
    }
}

/// Reads picked files off the UI thread: (upload items, names that couldn't be read or are too big).
fn read_uploads(paths: Vec<PathBuf>) -> (Vec<Value>, Vec<String>) {
    let mut items = Vec::new();
    let mut failed = Vec::new();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        let ok_size = std::fs::metadata(&path).is_ok_and(|m| m.len() <= crate::attach::MAX_BYTES);
        match std::fs::read(&path) {
            Ok(bytes) if ok_size => items.push(upload_item(&name, &bytes)),
            _ => failed.push(name),
        }
    }
    (items, failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn sizes_read_like_the_web_app() {
        assert_eq!(file_size(512), "512 B");
        assert_eq!(file_size(1536), "2 KB");
        assert_eq!(file_size(5 * 1024 * 1024 + 300_000), "5.3 MB");
    }

    #[test]
    fn upload_items_carry_a_data_url() {
        let v = upload_item("a.pdf", b"hi");
        assert_eq!(v["name"], "a.pdf");
        assert_eq!(v["kind"], "file");
        assert_eq!(v["data_url"], "data:application/pdf;base64,aGk=");
    }

    #[test]
    fn upload_errors_name_what_failed() {
        assert_eq!(upload_error(&[], 2, false), None);
        assert_eq!(upload_error(&["a.pdf".into()], 3, false).as_deref(), Some("\"a.pdf\" didn't upload. Try again."));
        assert_eq!(upload_error(&["a".into(), "b".into()], 2, false).as_deref(), Some("2 files didn't upload. Try again."));
        assert_eq!(upload_error(&[], 1, true).as_deref(), Some("That file didn't upload. Try again."));
    }
}
