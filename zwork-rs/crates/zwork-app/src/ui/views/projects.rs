//! Projects: the list, a project's card and the dialog to add or edit one.

use super::*;

fn with_alpha_local(c: Rgba, alpha: f32) -> Hsla {
    let mut h: Hsla = c.into();
    h.a = alpha.clamp(0.0, 1.0);
    h
}

/// Preview of the backend's default folder name: Documents\zWork\<cleaned name>.
fn project_folder_preview(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_matches('.').trim();
    let clean = if clean.is_empty() { "Project" } else { clean };
    format!("Documents\\zWork\\{clean}")
}

impl Root {
    /// Project card (ProjectView `Card`): raised paper card, folder icon tile,
    /// 13.5px semibold name, instructions preview clamped to 2 lines, faint mono
    /// folder path, footer with chat count + updated time. Hover eases the fill
    /// and lifts the border with a soft shadow.
    fn project_card(&self, key: &str, proj: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let name = pick_str(proj, &["name", "title"]).unwrap_or_else(|| "Project".into());
        let desc = pick_str(proj, &["instructions", "description", "context"]).unwrap_or_default();
        let project_id = proj.get("id").and_then(Value::as_str).unwrap_or("");
        let chats = self
            .chat_summaries
            .iter()
            .filter(|c| !project_id.is_empty() && c.project_id == project_id)
            .count();
        let folder = pick_str(proj, &["folder", "path", "dir"]).unwrap_or_default();
        let starred = proj.get("starred").and_then(Value::as_bool).unwrap_or(false);
        let updated = proj
            .get("updated_at")
            .or_else(|| proj.get("created_at"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let base = p.paper_raised;
        let hover = p.paper_raised.blend(p.overlay_hover);
        let proj_edit = proj.clone();
        let open_id = project_id.to_string();
        let edit_key = format!("proj_edit_{key}");
        hover_bg(format!("proj_card_{key}"), base, hover, cx, move |el, cx| {
            let mut el = el
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(300.))
                .min_h(px(152.))
                .gap(px(8.))
                .p(px(16.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.line)
                .hover(move |s| s.border_color(p.line_strong).shadow_sm())
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| this.open_project(&open_id, window, cx)));
            el = el.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .w_full()
                    .child(icon_tile(&p, IconName::FolderOpen, Tone::Neutral, false))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .when(starred, |d| d.child(widgets::icon(IconName::StarFill, p.warning, 14.)))
                            .child(
                                div()
                                    .id("project_card_edit")
                                    // Edit only: don't open the project underneath as well.
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(row_icon_btn(edit_key, IconName::Pencil, &p, cx, move |this, window, cx| {
                                        this.open_edit_project(&proj_edit, window, cx);
                                    })),
                            ),
                    ),
            );
            el = el.child(
                div()
                    .mt(px(2.))
                    .w_full()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name.clone()),
            );
            if !desc.is_empty() {
                el = el.child(
                    div()
                        .flex_1()
                        .min_h(px(0.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(p.ink_muted)
                        .line_clamp(2)
                        .child(desc.clone()),
                );
            } else {
                el = el.child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(p.ink_muted)
                        .child("No description yet"),
                );
            }
            if !folder.is_empty() {
                el = el.child(
                    // The folder's name, not its full path: where the files go, in plain words.
                    div()
                        .w_full()
                        .text_size(px(12.))
                        .text_color(p.ink_muted)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!("Folder: {}", std::path::Path::new(&folder).file_name().and_then(|n| n.to_str()).unwrap_or(&folder))),
                );
            }
            el = el.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .w_full()
                    .pt(px(2.))
                    .text_size(px(11.5))
                    .text_color(p.ink_muted)
                    .child(if chats == 0 {
                        "No chats yet".to_string()
                    } else {
                        format!("{chats} {}", if chats == 1 { "chat" } else { "chats" })
                    })
                    .when(updated > 0, |d| d.child(format!("Updated {}", rel_time(updated)))),
            );
            el
        })
    }

    fn project_grid(&self, list: &[&Value], cx: &mut Context<Self>) -> AnyElement {
        let mut grid = div().flex().flex_row().flex_wrap().gap(px(12.)).w_full();
        for (i, proj) in list.iter().enumerate() {
            let key = {
                let id = s(proj, "id");
                if id.is_empty() {
                    format!("p{i}")
                } else {
                    id
                }
            };
            grid = grid.child(self.project_card(&key, proj, cx));
        }
        // Empty cells the size of a card keep a lone last card as wide as its column
        // (the page fits three at most) while one column still fills a small window.
        for _ in 0..2 {
            grid = grid.child(div().flex_1().min_w(px(300.)).h(px(0.)));
        }
        grid.into_any_element()
    }

    pub(crate) fn render_projects(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let projects = self.projects.get("projects").and_then(Value::as_array).cloned().unwrap_or_default();
        // A project that was deleted falls through to the list.
        if let Some(proj) = projects.iter().find(|proj| self.active_project.as_deref() == Some(s(proj, "id").as_str())) {
            return self.render_project(proj, window, cx);
        }
        let search_input = cached_search_input(1, "Search projects", window, cx);
        let query = search_input.read(cx).value().trim().to_lowercase();

        let matches = |proj: &Value| -> bool {
            if query.is_empty() {
                return true;
            }
            let hay = format!(
                "{} {}",
                pick_str(proj, &["name", "title"]).unwrap_or_default().to_lowercase(),
                pick_str(proj, &["instructions", "description", "context"]).unwrap_or_default().to_lowercase()
            );
            hay.contains(&query)
        };
        let starred: Vec<&Value> = projects
            .iter()
            .filter(|proj| proj.get("starred").and_then(Value::as_bool).unwrap_or(false) && matches(proj))
            .collect();
        let rest: Vec<&Value> = projects
            .iter()
            .filter(|proj| !proj.get("starred").and_then(Value::as_bool).unwrap_or(false) && matches(proj))
            .collect();

        let new_project_btn = |key: &'static str, cx: &mut Context<Root>| -> AnyElement {
            vbtn(key, Some(IconName::Plus), "New project", VBtn::Primary, false, &p, cx, |this, window, cx| {
                this.open_new_project(window, cx);
            })
        };
        let actions = new_project_btn("projects_new", cx);

        // Search only once there's enough to search (design.md: 5+ items), or while a search is typed.
        let toolbar = if projects.is_empty() || (projects.len() < 5 && query.is_empty()) {
            None
        } else {
            Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .child(div().w(px(260.)).child(widgets::input_box(&p, &search_input)))
                    .into_any_element(),
            )
        };

        let content: AnyElement = if projects.is_empty() {
            if self.projects_loaded {
                let cta = new_project_btn("projects_empty_new", cx);
                self.empty_state(
                    IconName::FolderOpen,
                    "No projects yet",
                    "A project keeps related chats together, with instructions and files zWork uses in every one of them.",
                    Some(cta),
                )
            } else {
                self.empty_state(IconName::FolderOpen, "Loading projects…", "Gathering your projects.", None)
            }
        } else if starred.is_empty() && rest.is_empty() {
            div()
                .w_full()
                .py(px(40.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(p.ink_muted)
                        .child(format!("No projects match “{}”.", search_input.read(cx).value().trim())),
                )
                .into_any_element()
        } else if !starred.is_empty() {
            let mut col = div().flex().flex_col().gap(px(24.)).w_full().child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .w_full()
                    .child(section_heading(&p, "Starred", Some(starred.len()), None))
                    .child(self.project_grid(&starred, cx)),
            );
            if !rest.is_empty() {
                col = col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .w_full()
                        .child(section_heading(&p, "All projects", Some(rest.len()), None))
                        .child(self.project_grid(&rest, cx)),
                );
            }
            col.into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .w_full()
                .child(section_heading(&p, "All projects", Some(rest.len()), None))
                .child(self.project_grid(&rest, cx))
                .into_any_element()
        };

        self.page_shell_full(
            "projects_scroll",
            "Projects",
            "Keep the chats, instructions and files for one piece of work together.",
            Some(actions),
            toolbar,
            content,
            window,
            cx,
        )
    }

    /// Window-level "New project" dialog: Name, optional purpose, and the new
    /// folder preview. Submitting POSTs /api/projects and refreshes the cards.
    pub(crate) fn render_new_project_modal(
        &self,
        pane_left: f32,
        seam: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let name = self.project_name_input.read(cx).value().trim().to_string();
        let can_create = !name.is_empty() && !self.project_creating;
        let preview = project_folder_preview(&name);
        let editing = self.project_edit_id.clone();

        let close_x = div()
            .id("project_modal_close")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.close_new_project(cx)))
            .child(widgets::icon(IconName::X, p.ink_muted, 15.));

        let label = |text: &'static str| -> Div {
            div()
                .text_size(px(12.5))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .child(text)
        };

        // Inputs sit inside their own bordered shells so the focus state uses
        // the Parchment hairline instead of the component theme's heavy ring.
        let name_shell = div()
            .w_full()
            .h(px(40.))
            .flex()
            .items_center()
            .rounded(px(9.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden()
            .child(
                gpui_kit::component::input::Input::new(&self.project_name_input)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .cleanable(false)
                    .h(px(38.)),
            );
        let desc_shell = div()
            .w_full()
            .rounded(px(9.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden()
            .child(
                gpui_kit::component::input::Textarea::new(&self.project_desc_input)
                    .appearance(false)
                    .bordered(false)
                    .h(px(74.)),
            );

        let folder_box = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(p.line_soft)
            .bg(p.paper_sunken)
            .px(px(12.))
            .py(px(10.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(widgets::icon(IconName::Folder, p.ink_muted, 14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.5))
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(preview),
                    ),
            )
            .child(
                div()
                    .pl(px(22.))
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(p.ink_faint)
                    .child("A new folder is made here for the project's files."),
            );

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(4.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(label("Name"))
                    .child(name_shell),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .child(label("What's it for?"))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(p.ink_faint)
                                    .child("(optional)"),
                            ),
                    )
                    .child(desc_shell),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(label(if editing.is_some() { "Instructions" } else { "Folder" }))
                    .child(if editing.is_some() {
                        div()
                            .w_full()
                            .rounded(px(9.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.paper)
                            .overflow_hidden()
                            .child(
                                gpui_kit::component::input::Textarea::new(&self.project_instr_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .h(px(110.)),
                            )
                            .into_any_element()
                    } else {
                        folder_box.into_any_element()
                    }),
            );
        if let Some(id) = editing.as_deref() {
            body = body.child(self.render_project_extras(id, window, cx));
        }
        if let Some(err) = self.project_error.clone().filter(|e| !e.is_empty()) {
            body = body.child(
                div()
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(with_alpha_local(p.error, 0.35))
                    .bg(with_alpha_local(p.error, 0.08))
                    .px(px(10.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(p.error)
                    .whitespace_normal()
                    .child(err),
            );
        }

        let header = div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(12.))
            .w_full()
            .px(px(20.))
            .pt(px(18.))
            .pb(px(2.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper_sunken)
                    .child(widgets::icon(IconName::FolderOpen, p.ink_muted, 17.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pt(px(1.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(if editing.is_some() { "Edit project" } else { "New project" }),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(p.ink_muted)
                            .child("A home for one piece of work and everything it needs."),
                    ),
            )
            .child(close_x);

        let cancel = vbtn(
            "project_modal_cancel",
            None,
            "Cancel",
            VBtn::Secondary,
            self.project_creating,
            &p,
            cx,
            |this, _w, cx| this.close_new_project(cx),
        );
        let create = vbtn(
            "project_modal_create",
            None,
            match (self.project_creating, editing.is_some()) {
                (true, _) => "Saving…",
                (false, true) => "Save changes",
                (false, false) => "Create project",
            },
            VBtn::Primary,
            !can_create,
            &p,
            cx,
            |this, _w, cx| this.submit_new_project(cx),
        );
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .w_full()
            .px(px(20.))
            .pt(px(14.))
            .pb(px(18.))
            .when_some(editing.clone(), |d, id| {
                // Asks in the shared confirm dialog, like deleting a note.
                let name = self.project_name_input.read(cx).value().trim().to_string();
                let del = page::button("project_modal_del", "Delete project…", page::Kind::QuietDanger).disabled(self.project_creating).on(&p, window, cx, move |this, _w, cx| {
                    let id = id.clone();
                    let question = page::Confirm {
                        title: format!("Delete {}?", page::quoted(if name.is_empty() { "this project" } else { &name })).into(),
                        body: "Its chats move to your main list, and its files stay on your computer.".into(),
                        keep: "Keep project".into(),
                        confirm: "Delete project".into(),
                        action: page::act(move |this, _, cx| this.delete_project(id.clone(), cx)),
                    };
                    this.ask(question, cx);
                });
                d.child(div().mr_auto().child(del))
            })
            .child(cancel)
            .child(create);

        dialog_overlay("project_modal", 460., pane_left, seam, header, body, footer, &p, cx, |this, cx| this.close_new_project(cx))
    }
}
