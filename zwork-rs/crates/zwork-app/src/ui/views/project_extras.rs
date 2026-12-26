//! One project's page, and the side panels from the React `ProjectView`: the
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
    instructions: String,
    memory: String,
    timeline: String,
    uploading: bool,
    error: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    id: String::new(),
    files: None,
    folder_missing: false,
    instructions: String::new(),
    memory: String::new(),
    timeline: String::new(),
    uploading: false,
    error: None,
});

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// How many files the project's folder holds, once its page has loaded them.
pub(crate) fn file_count(id: &str) -> Option<usize> {
    with(|s| if s.id == id { s.files.as_ref().map(Vec::len) } else { None })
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

    /// Loads the folder's files and the project's notes, for its page and the Edit project dialog.
    pub(crate) fn load_project_extras(&mut self, id: String, cx: &mut Context<Self>) {
        with(|s| *s = State { id: id.clone(), ..State::default() });
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let text = |v: Option<Value>| v.and_then(|v| v.get("content").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            let instructions = text(api.get(&format!("/api/projects/{id}/context")).await.ok());
            let memory = text(api.get(&format!("/api/projects/{id}/memory")).await.ok());
            let timeline = text(api.get(&format!("/api/projects/{id}/timeline")).await.ok());
            let (files, missing) = fetch_files(&api, &id).await;
            with(|s| {
                if s.id == id {
                    s.instructions = instructions;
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

    /// One project (`ProjectDetail` in React): a way back, its name and what it's for,
    /// a message box that starts a chat in it, its chats, and beside them (below in a
    /// narrower window) the instructions, folder and notes zWork uses in every chat here.
    ///
    /// shortcut: the name, description and instructions change in the Edit project
    /// dialog, not in place as in React; upgrade with inline fields.
    pub(super) fn render_project(&self, proj: &Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(proj, "id");
        let name = s(proj, "name");
        let starred = proj.get("starred").and_then(Value::as_bool).unwrap_or(false);

        let back = page::button("project_back", "Projects", page::Kind::Quiet)
            .small()
            .icon(IconName::ArrowLeft)
            .on(&p, window, cx, |this, window, cx| this.open_view(View::Projects, window, cx));
        let description = s(proj, "description");
        let (edit, rename, instr) = (proj.clone(), proj.clone(), proj.clone());
        let star_id = id.clone();
        let star = page::icon_button("project_star", if starred { IconName::StarFill } else { IconName::Star }, if starred { "Unstar" } else { "Star" }, &p, window, cx, move |this, _, cx| {
            this.star_project(&star_id, !starred, cx)
        });
        // React fills a starred project's star in the warning colour.
        let star = div().when(starred, |d| d.text_color(p.warning)).child(star);
        let doomed = proj.clone();
        let menu = page::row_menu(
            "project_more",
            format!("More for {name}"),
            vec![
                page::menu_item("Rename", IconName::Pencil, move |this, window, cx| this.open_edit_project(&rename, window, cx)),
                page::menu_item("Edit instructions", IconName::FileText, move |this, window, cx| this.open_edit_project(&instr, window, cx)),
                page::danger_item("Delete project", IconName::Trash, move |this, _, cx| this.ask_delete_project(&doomed, cx)),
            ],
            &p,
            window,
            cx,
        );
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .mb(px(20.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(div().truncate().text_size(px(22.)).line_height(px(30.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(name.clone()))
                    .child(page::done(
                        page::clickable("project_description", "What this project is for", &p, cx, move |this, window, cx| this.open_edit_project(&edit, window, cx))
                            .mt(px(2.))
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(if description.trim().is_empty() { p.ink_faint } else { p.ink_muted })
                            .child(if description.trim().is_empty() { "Add what this project is for".to_string() } else { description }),
                    )),
            )
            .child(div().flex().flex_none().items_center().gap(px(2.)).pt(px(4.)).child(star).child(menu));

        // Newest first, as the sidebar keeps them.
        let chats: Vec<_> = self.chat_summaries.iter().filter(|c| c.project_id == id).collect();
        let chat_list: AnyElement = if chats.is_empty() {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .rounded(px(16.))
                .border_1()
                .border_dashed()
                .border_color(p.line_strong)
                .p(px(16.))
                .child(div().mt(px(2.)).child(widgets::icon(IconName::MessageSquare, p.ink_faint, 16.)))
                .child(div().text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_muted).child("No chats yet. Ask something above to start one. Chats here are kept with this project and use its instructions and files."))
                .into_any_element()
        } else {
            let rows = chats
                .iter()
                .map(|c| {
                    let chat_id = c.id.clone();
                    let title = if c.title.trim().is_empty() { "Untitled chat".to_string() } else { c.title.clone() };
                    let mut row = page::list_row(format!("project_chat_{}", c.id), title)
                        .leading(icon_tile(&p, IconName::MessageSquare, Tone::Neutral, false))
                        .trailing(page::row_note(&p, page::time_ago(c.updated_at)));
                    if !c.preview.trim().is_empty() {
                        row = row.second(c.preview.clone());
                    }
                    row.open(move |this, window, cx| this.open_chat(&chat_id, window, cx))
                })
                .collect();
            page::list_group(rows, &p, window, cx)
        };
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .child(header)
            .child(self.render_composer(window, cx, true))
            .child(page::section(&p, "Chats", (!chats.is_empty()).then_some(chats.len()), None, chat_list).mt(px(28.)));

        let side = self.render_project_extras(proj, true, window, cx);
        let wide = window.viewport_size().width.as_f32() >= 1280.;
        let columns = if wide {
            div().flex().items_start().gap(px(40.)).w_full().child(main).child(div().flex_none().w(px(300.)).border_l_1().border_color(p.line).pl(px(32.)).child(side))
        } else {
            div().flex().flex_col().gap(px(40.)).w_full().child(main).child(side)
        };
        let col = div().flex().flex_col().w_full().max_w(px(1080. + 48.)).px(px(24.)).pt(px(32.)).pb(px(64.)).child(div().flex().mb(px(16.)).ml(px(-8.)).child(back)).child(columns);
        let scroll = window.use_keyed_state("project_scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let area = div().id("project_scroll").size_full().overflow_y_scroll().track_scroll(&scroll).child(div().w_full().flex().justify_center().child(col));
        gpui_kit::base::Scrollbar::bind_scroll_parent(area, Rc::new(scroll), gpui_kit::base::ScrollbarAxis::Vertical).into_any_element()
    }

    fn star_project(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        if let Some(list) = self.projects.get_mut("projects").and_then(Value::as_array_mut) {
            for proj in list.iter_mut().filter(|q| q.get("id").and_then(Value::as_str) == Some(id)) {
                proj["starred"] = json!(on);
            }
        }
        cx.notify();
        let (api, id) = (self.api.clone(), id.to_string());
        // A failed save reloads the list, which puts the star back.
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let saved = api.patch(&format!("/api/projects/{}", crate::api::urlencode(&id)), json!({ "starred": on })).await;
            if saved.is_err() || saved.as_ref().is_ok_and(|v| v.get("error").is_some()) {
                if let Ok(v) = api.list_projects().await {
                    let _ = tx.send(AppEvent::ProjectsLoaded(Ok(v))).await;
                }
            }
        });
    }

    /// Instructions, the folder and remembered notes: the side of a project's page.
    pub(super) fn render_project_extras(&self, proj: &Value, with_instructions: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(proj, "id");
        let (files, missing, memory, timeline, uploading, error, instructions) = {
            let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if g.id != id {
                return div().into_any_element();
            }
            (g.files.clone(), g.folder_missing, g.memory.clone(), g.timeline.clone(), g.uploading, g.error.clone(), g.instructions.trim().to_string())
        };
        let panel = |title: &str, count: Option<usize>, action: Option<AnyElement>, body: AnyElement| {
            div()
                .flex()
                .flex_col()
                .py(px(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .min_h(px(28.))
                        .mb(px(6.))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child(title.to_string())
                                .when_some(count, |d, n| d.child(div().font_weight(FontWeight::NORMAL).text_color(p.ink_faint).child(n.to_string()))),
                        )
                        .children(action),
                )
                .child(body)
        };

        let count = files.as_ref().map_or(0, Vec::len);
        let folder = s(proj, "folder");
        let list: AnyElement = if missing {
            div()
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_raised)
                .px(px(12.))
                .py(px(10.))
                .text_size(px(12.5))
                .line_height(px(20.))
                .text_color(p.ink_muted)
                .child("zWork can't find this folder. It may have been moved, renamed or be on a drive that isn't connected. Until it's back, chats here save their work in zWork's own folder.")
                .into_any_element()
        } else {
            match files {
                None => page::loading_row("project_files_loading", "Loading the files…", &p),
                Some(list) if list.is_empty() => page::done(
                    page::clickable("project_files_empty", "Add files", &p, cx, |this, _, cx| this.add_project_files(cx))
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .rounded(px(12.))
                        .px(px(8.))
                        .py(px(8.))
                        .mx(px(-8.))
                        .hover(move |st| st.bg(p.overlay_hover))
                        .child(div().mt(px(3.)).child(widgets::icon(IconName::Upload, p.ink_faint, 14.)))
                        .child(div().text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_muted).child("This folder is empty. Add files zWork should use, like PDFs, spreadsheets or documents. They're copied into the folder.")),
                ),
                Some(list) => {
                    let mut rows = div().id("project_files").flex().flex_col().max_h(px(240.)).overflow_y_scroll().mx(px(-6.));
                    for (i, f) in list.iter().enumerate() {
                        let path = s(f, "path");
                        let label = pick_str(f, &["display_name", "name"]).unwrap_or_default();
                        rows = rows.child(page::done(
                            page::clickable(format!("project_file_{i}"), format!("Open {label}"), &p, cx, move |this, _, cx| this.open_file(&path, false, cx))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(8.))
                                .px(px(6.))
                                .py(px(4.))
                                .hover(move |st| st.bg(p.overlay_hover))
                                .child(widgets::icon(IconName::FileText, p.ink_faint, 14.))
                                .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(12.5)).text_color(p.ink).child(label))
                                .child(div().flex_none().text_size(px(11.)).text_color(p.ink_faint).child(file_size(f.get("size").and_then(Value::as_u64).unwrap_or(0)))),
                        ));
                    }
                    rows.into_any_element()
                }
            }
        };
        let actions = (!missing).then(|| {
            let mut a = div().flex().items_center().gap(px(2.));
            if !folder.is_empty() {
                let path = std::path::PathBuf::from(&folder);
                a = a.child(page::icon_button("project_show_folder", IconName::FolderOpen, "Show folder", &p, window, cx, move |_, _, _| {
                    let _ = crate::open::open_path(&path);
                }));
            }
            a.child(page::icon_button("project_add_files", IconName::Plus, if uploading { "Adding files" } else { "Add files" }, &p, window, cx, |this, _w, cx| {
                if !with(|s| s.uploading) {
                    this.add_project_files(cx)
                }
            }))
            .into_any_element()
        });
        let friendly = page::friendly_path(&folder);
        let mut body = div().flex().flex_col();
        if !folder.is_empty() {
            body = body.child(div().mt(px(-4.)).mb(px(8.)).truncate().text_size(px(11.5)).text_color(p.ink_faint).child(friendly));
        }
        body = body.child(list);
        if let Some(e) = error {
            body = body.child(div().mt(px(8.)).text_size(px(12.)).text_color(p.error_text()).child(e));
        }
        let folder_panel = panel("Folder", (count > 0).then_some(count), actions, body.into_any_element());

        // The first panel starts at the top of the column, as React's `first-child:pt-0`.
        let mut col = div().flex().flex_col().w_full();
        if with_instructions {
            let edit = proj.clone();
            let instructions_panel = if instructions.is_empty() {
                let add = page::button("project_instructions_add", "Add instructions", page::Kind::Secondary).icon(IconName::Plus).on(&p, window, cx, move |this, window, cx| this.open_edit_project(&edit, window, cx));
                panel(
                    "Instructions",
                    None,
                    None,
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(12.))
                        .child(div().text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_muted).child("Tell zWork how to work on this project: who it's for, what to include, the tone to use."))
                        .child(add)
                        .into_any_element(),
                )
            } else {
                let pencil = page::icon_button("project_instructions_edit", IconName::Pencil, "Edit instructions", &p, window, cx, move |this, window, cx| this.open_edit_project(&edit, window, cx));
                let all_key = format!("project_instructions_all_{id}");
                let long = instructions.len() > 280 || instructions.lines().count() > 6;
                let open = ui_expanded(&all_key);
                let mut body = div().flex().flex_col().child(div().text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_soft).when(long && !open, |d| d.line_clamp(6)).child(instructions));
                if long {
                    body = body.child(div().mt(px(4.)).flex().child(page::button("project_instructions_more", if open { "Show less" } else { "Show all" }, page::Kind::Quiet).small().on(&p, window, cx, move |_, _, cx| {
                        ui_toggle(&all_key);
                        cx.notify();
                    })));
                }
                panel("Instructions", None, Some(pencil), body.into_any_element())
            };
            col = col.child(instructions_panel.pt(px(0.))).child(div().h(px(1.)).bg(p.line)).child(folder_panel);
        } else {
            col = col.child(folder_panel.pt(px(0.)));
        }
        // Only shown when there are notes; zWork reads them in every chat here.
        if !memory.trim().is_empty() || !timeline.trim().is_empty() {
            let mut notes = div().flex().flex_col().gap(px(8.)).w_full();
            if !memory.trim().is_empty() {
                notes = notes.child(
                    div()
                        .id("project_memory")
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .text_size(px(12.5))
                        .child(crate::ui::markdown_view::render_markdown(&memory, &p, "project_memory_md", None, window, cx)),
                );
            }
            if !timeline.trim().is_empty() {
                let open = ui_expanded("project_history");
                let mut history = div().mt(px(12.)).pt(px(8.)).border_t_1().border_color(p.line).child(page::fold("project_history", "History", open, &p, window, cx, |_this, _w, cx| {
                    ui_toggle("project_history");
                    cx.notify();
                }));
                if open {
                    history = history.child(
                        div()
                            .id("project_timeline")
                            .mt(px(4.))
                            .max_h(px(240.))
                            .overflow_y_scroll()
                            .text_size(px(12.))
                            .text_color(p.ink_soft)
                            .child(crate::ui::markdown_view::render_markdown(&timeline, &p, "project_timeline_md", None, window, cx)),
                    );
                }
                notes = notes.child(history);
            }
            col = col.child(div().h(px(1.)).bg(p.line)).child(panel("What zWork remembers", None, None, notes.into_any_element()));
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
