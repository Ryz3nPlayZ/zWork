//! Left sidebar: brand row, navigation, projects, chat history, account menu.
//! Mirrors app/src/components/Sidebar.tsx, with the house motion tokens
//! (140ms hover colour fades, 120ms press dip, 900ms logo spin, 300ms Glide
//! highlight slide, 260ms menu-in) and a hover-revealed row menu for chats.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{Root, SettingsTab, View};
use crate::model::ChatSummaryUi;
use crate::shortcuts;
use crate::theme::Palette;
use crate::ui::chat_export::ExportFormat;
use crate::ui::motion::{self, Feel};
use crate::ui::widgets;

/// Compact sidebar row height (28px).
const ROW_H: f32 = 28.0;
/// Gap between nav rows (gap-0.5).
const NAV_GAP: f32 = 2.0;
/// Chat row height (py-1.5 + 18px line = 30).
const CHAT_H: f32 = 30.0;
/// SectionLabel height (h-6) and the list's top offset below it.
const LABEL_H: f32 = 24.0;
/// Glide highlight slide: 300ms ease-snap (`cubic-bezier(.32,.72,0,1)`).
const DUR_GLIDE: Duration = Duration::from_millis(300);
// ---------------------------------------------------------------------------
// Chat row menu (window-level overlay; state lives in GPUI keyed state)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(crate) struct ChatMenuState {
    /// Chat whose row menu is open.
    pub chat_id: String,
    /// Window-space point where the row's ellipsis button was pressed.
    pub anchor: (f32, f32),
    /// "Delete chat" was clicked once; the next click deletes.
    pub confirm_delete: bool,
    /// "Move to project…" was clicked: the menu lists the projects instead.
    pub picking: bool,
}

/// Window-scoped keyed state holding the open chat row menu (same mechanism as
/// `motion::Feel`, so the shell needs no extra `Root` fields). Must be called
/// at the root element-id scope (top of `render_main` / `render_sidebar`).
pub(crate) fn chat_menu_entity(window: &mut Window, cx: &mut App) -> Entity<Option<ChatMenuState>> {
    window.use_keyed_state("shell.chat_row_menu", cx, |_, _| None::<ChatMenuState>)
}

const CHAT_MENU_ITEM_H: f32 = 34.0;
/// The panel's 4px padding and 1px border, top and bottom.
const CHAT_MENU_EDGE: f32 = 10.0;
/// The hairline between moving and the rest: 4px above and below it.
const CHAT_MENU_RULE: f32 = 9.0;
/// "Move to", above the projects.
const CHAT_MENU_TITLE_H: f32 = 28.0;
/// The list of projects scrolls past this (`max-h-[220px]`).
const CHAT_MENU_LIST_MAX: f32 = 220.0;

/// Move, two exports and delete, plus "Remove from …" when the chat is in a project.
fn chat_menu_h(in_project: bool) -> f32 {
    let items = if in_project { 5.0 } else { 4.0 };
    items * CHAT_MENU_ITEM_H + CHAT_MENU_RULE + CHAT_MENU_EDGE
}

/// The menu while it lists the projects to move to; with none, one line says so.
fn project_picker_h(projects: usize) -> f32 {
    (CHAT_MENU_TITLE_H + projects.max(1) as f32 * CHAT_MENU_ITEM_H).min(CHAT_MENU_LIST_MAX) + CHAT_MENU_EDGE
}

/// Below the pressed ellipsis, or above it when the menu would leave the window.
fn chat_menu_top(anchor_y: f32, window_h: f32, menu_h: f32) -> f32 {
    let below = anchor_y + 16.0;
    if below + menu_h + 8.0 > window_h {
        (anchor_y - menu_h - 16.0).max(8.0)
    } else {
        below
    }
}

#[derive(Clone)]
enum ChatMenuAction {
    PickProject,
    /// Into this project; empty takes the chat out of its project.
    Move(String),
    Export(ExportFormat),
    Delete,
}

impl Root {
    /// Window-level popover for the chat row menu (`RowMenu` in Sidebar.tsx):
    /// a click-away backdrop plus a 200px panel to move the chat to a project,
    /// export it or delete it. Anchored to the pressed ellipsis (`right-0
    /// top-full mt-1`, clamped to stay on screen).
    pub(crate) fn render_chat_menu_overlay(
        &self,
        menu: &ChatMenuState,
        entity: Entity<Option<ChatMenuState>>,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        const MENU_W: f32 = 200.0;
        let viewport = window.viewport_size();
        let vw = viewport.width.as_f32();
        let vh = viewport.height.as_f32();
        let (ax, ay) = menu.anchor;

        // The project the chat is in, and the ones it can move to.
        let in_id = self.chat_summaries.iter().find(|c| c.id == menu.chat_id).map(|c| c.project_id.clone()).unwrap_or_default();
        let all = self.projects.get("projects").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let (inside, others): (Vec<_>, Vec<_>) =
            recent_projects(all, &self.chat_summaries).into_iter().partition(|(id, _)| *id == in_id);
        let in_name = inside.into_iter().next().map(|(_, name)| name);

        // The ellipsis is 28px wide; `right-1 top-full mt-1` puts the panel's right
        // edge at the row's right inset and its top just under the button.
        let right = (ax + 16.0).min(vw - 8.0);
        let left = (right - MENU_W).max(8.0);
        let menu_h = if menu.picking { project_picker_h(others.len()) } else { chat_menu_h(in_name.is_some()) };
        let top = chat_menu_top(ay, vh, menu_h);

        // Click-away backdrop.
        let close_entity = entity.clone();
        let backdrop = div()
            .id("shell_chat_menu_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                move |_ev: &MouseDownEvent, _w: &mut Window, cx: &mut App| {
                    close_entity.update(cx, |v, cx| {
                        if v.is_some() {
                            *v = None;
                            cx.notify();
                        }
                    });
                },
            );

        let mut item = |id: String, label: String, icon: IconName, color: Rgba, action: ChatMenuAction| {
            chat_menu_item(menu, &entity, id, label, icon, color, action, p, window, cx)
        };
        let panel = div()
            .id("shell_chat_menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(MENU_W))
            .h(px(menu_h))
            .flex()
            .flex_col()
            .p(px(4.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow_lg()
            .occlude();
        let panel = if menu.picking {
            let title = div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(CHAT_MENU_TITLE_H))
                .px(px(10.))
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink_muted)
                .child("Move to");
            let empty = others.is_empty();
            let rows: Vec<_> = others
                .into_iter()
                .map(|(id, name)| item(format!("shell_chat_menu_to_{id}"), name, IconName::Folder, p.ink, ChatMenuAction::Move(id)))
                .collect();
            panel.child(
                div()
                    .id("shell_chat_menu_projects")
                    .size_full()
                    .overflow_y_scroll()
                    .child(title)
                    .when(empty, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .h(px(CHAT_MENU_ITEM_H))
                                .px(px(10.))
                                .text_size(px(12.))
                                .text_color(p.ink_muted)
                                .child("No other projects yet."),
                        )
                    })
                    .children(rows),
            )
        } else {
            let mut item = |id: &str, label: &str, icon, color, action| item(format!("shell_chat_menu_{id}"), label.to_string(), icon, color, action);
            panel
                .child(item("move", "Move to project…", IconName::FolderInput, p.ink, ChatMenuAction::PickProject))
                .children(in_name.map(|name| {
                    item("remove", &format!("Remove from {name}"), IconName::FolderMinus, p.ink, ChatMenuAction::Move(String::new()))
                }))
                .child(div().flex_none().h(px(1.)).bg(p.line).my(px(4.)))
                .child(item("word", "Export to Word", IconName::FileText, p.ink, ChatMenuAction::Export(ExportFormat::Word)))
                .child(item("pdf", "Export to PDF", IconName::FileText, p.ink, ChatMenuAction::Export(ExportFormat::Pdf)))
                .child(item(
                    "delete",
                    if menu.confirm_delete { "Yes, delete" } else { "Delete chat" },
                    IconName::Trash,
                    p.error,
                    ChatMenuAction::Delete,
                ))
        };
        // Upstream row menu uses `animate-fade-in` (180ms ease-out, opacity +
        // 2px rise), unlike the account menu's 260ms `menu-in`.
        let panel = panel.with_animation(
            motion::key("shell.chat_menu_in", menu.chat_id.clone()),
            Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth),
            move |el, d| el.opacity(d).top(px(top + 2.0 * (1.0 - d))),
        );

        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .child(backdrop)
            .child(panel)
            .into_any_element()
    }
}

/// One row of the chat menu. Asking to delete, or for the projects, keeps the menu open.
#[allow(clippy::too_many_arguments)]
fn chat_menu_item(
    menu: &ChatMenuState,
    entity: &Entity<Option<ChatMenuState>>,
    id: String,
    label: String,
    icon: IconName,
    color: Rgba,
    action: ChatMenuAction,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let feel = Feel::new(motion::key("shell.chat_menu", id.clone()), window, cx);
    let fx = feel.sample(window, cx);
    let bg = motion::mix(
        motion::mix(motion::clear(p.overlay_hover), p.overlay_hover, fx.hover),
        p.overlay_selected,
        fx.press,
    );
    let entity = entity.clone();
    let chat_id = menu.chat_id.clone();
    let ask_first = matches!(action, ChatMenuAction::Delete) && !menu.confirm_delete;
    let pick = matches!(action, ChatMenuAction::PickProject);
    div()
        .id(SharedString::from(id))
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .w_full()
        .h(px(CHAT_MENU_ITEM_H))
        .px(px(10.))
        .rounded(px(8.))
        .bg(bg)
        .opacity(fx.press_opacity())
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(color)
        .cursor_pointer()
        .on_hover(feel.on_hover())
        .on_mouse_down(MouseButton::Left, feel.on_down())
        .on_mouse_up(MouseButton::Left, feel.on_up())
        .on_mouse_up_out(MouseButton::Left, feel.on_up())
        .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
            entity.update(cx, |v, cx| {
                match v.as_mut() {
                    Some(menu) if ask_first => menu.confirm_delete = true,
                    Some(menu) if pick => menu.picking = true,
                    _ => *v = None,
                }
                cx.notify();
            });
            match &action {
                ChatMenuAction::Export(format) => this.export_chat(&chat_id, *format, cx),
                ChatMenuAction::Move(project) => this.move_chat(&chat_id, project.clone(), cx),
                ChatMenuAction::Delete if !ask_first => this.delete_chat(&chat_id, cx),
                ChatMenuAction::Delete | ChatMenuAction::PickProject => cx.notify(),
            }
        }))
        .child(widgets::icon(icon, if color == p.ink { p.ink_muted } else { color }, 14.))
        .child(div().flex_1().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child(label))
        .when(pick, |d| d.child(widgets::icon(IconName::ChevronRight, p.ink_faint, 14.)))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Glide: one sliding highlight per sidebar list group (Glide.tsx)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct GlideState {
    hovered: Option<usize>,
    /// Last hovered index; the highlight rests here while it fades out, so the
    /// next group entry fades in place instead of flying in from elsewhere.
    last: usize,
}

/// A sliding hover highlight shared by the rows of one list group. Rows have
/// fixed heights, so the highlight's top is `idx * pitch`; it glides between
/// rows over 300ms ease-snap and fades over 140ms. Active rows keep their own
/// `bg-state-selected`, so the highlight steps aside while one is hovered.
#[derive(Clone)]
struct Glide {
    scope: ElementId,
    state: Entity<GlideState>,
}

impl Glide {
    fn new(name: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let scope = ElementId::Name(name.into());
        let state = window.with_id(scope.clone(), |window| {
            window.use_keyed_state("glide.state", cx, |_, _| GlideState::default())
        });
        Self { scope, state }
    }

    /// Hover callback for row `idx` (forwarded through `Feel::on_hover_with`).
    fn listener(&self, idx: usize) -> impl Fn(bool, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        move |is_hovered: bool, _w: &mut Window, cx: &mut App| {
            state.update(cx, |s, cx| {
                if is_hovered {
                    if s.hovered != Some(idx) || s.last != idx {
                        s.hovered = Some(idx);
                        s.last = idx;
                        cx.notify();
                    }
                } else if s.hovered == Some(idx) {
                    s.hovered = None;
                    cx.notify();
                }
            });
        }
    }

    /// Absolute highlight layer for the group. `top_of` maps a row index to
    /// its offset inside the group's (unpadded) relative container.
    fn highlight(
        &self,
        top_of: impl Fn(usize) -> f32,
        active: Option<usize>,
        height: f32,
        p: &Palette,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let s = *self.state.read(cx);
        let visible = s.hovered.is_some() && s.hovered != active;
        let target_top = top_of(s.hovered.unwrap_or(s.last));
        let (top, op) = window.with_id(self.scope.clone(), |window| {
            let top: f32 = motion::tween_value("glide.top", target_top, motion::snap(DUR_GLIDE), window, cx);
            let op: f32 = motion::tween_value(
                "glide.opacity",
                if visible { 1.0_f32 } else { 0.0 },
                motion::smooth(motion::DUR_HOVER),
                window,
                cx,
            );
            (top, op)
        });
        div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .top(px(top))
            .h(px(height))
            .rounded(px(6.))
            .bg(p.overlay_hover)
            .opacity(op)
    }
}

// ---------------------------------------------------------------------------
// Sidebar
// ---------------------------------------------------------------------------

impl Root {
    /// Applies a scroll-wheel event that landed on an `.occlude()`d sidebar row
    /// to the sidebar's scroll container. `occlude()` stops GPUI's hit test at
    /// the row (so clicks beat the window drag surface), which also hides the
    /// scroll container's own hitbox; forwarding here keeps the list scrollable
    /// while the pointer is over rows, tags and the Projects toggle.
    pub(crate) fn forward_sidebar_scroll(
        &mut self,
        ev: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = ev.delta.pixel_delta(window.line_height());
        let handle = &self.sidebar_scroll;
        let max = handle.max_offset();
        let cur = handle.offset();
        let limit = max.y.max(px(0.0));
        let next_y = (cur.y + delta.y).clamp(-limit, px(0.0));
        if next_y != cur.y {
            handle.set_offset(point(cur.x, next_y));
            cx.notify();
        }
    }

    pub(crate) fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let logo_path = if p.is_dark { "brand/zwork-paper.svg" } else { "brand/zwork-ink.svg" };

        // Brand row: header `px-2 pb-1 pt-2`; trigger `logo-hover-trigger press
        // flex items-center gap-2.5 rounded-lg p-1.5 pl-2`; Logo 28 + spin target;
        // wordmark 14 semibold, lowercase z + Work.
        // `.logo-hover-trigger .logo-spin-target`: the logo rotates a full turn
        // (-360deg) and scales to 1.12 over 900ms with the house smooth curve
        // while the row is hovered.
        let brand_feel = Feel::new(motion::key("sidebar.brand", "row"), window, cx);
        let brand_fx = brand_feel.sample(window, cx);
        // Logo spin (upstream `.logo-hover-trigger:hover .logo-spin-target`:
        // rotateZ(-360deg) scale(1.12), 900ms ease-smooth). Driven by a keyed
        // CSS-like transition of 0 → 1 while the brand row is hovered rather
        // than a conditionally mounted `with_animation`: the element is always
        // the same, the tween requests frames every tick until it settles,
        // retargets from the live pose if hover changes mid-flight, and unwinds
        // back to 0° / 1.0 over 900ms on hover-out instead of snapping.
        let spin: f32 = window.with_id("sidebar.brand.logo", |window| {
            motion::tween_value(
                "spin",
                if brand_fx.hovered { 1.0_f32 } else { 0.0 },
                motion::smooth(motion::DUR_LOGO),
                window,
                cx,
            )
        });
        let logo_scale = 1.0 + (motion::LOGO_SCALE - 1.0) * spin;
        // Pass radians directly: `percentage(-spin)` would trip GPUI's debug
        // assertion that percentage inputs stay within 0..=1.
        let logo = svg()
            .path(logo_path)
            .flex_shrink_0()
            .size(px(28.))
            .text_color(p.ink)
            .with_transformation(
                Transformation::rotate(radians(-spin * std::f32::consts::TAU))
                    .with_scaling(size(logo_scale, logo_scale)),
            );
        let brand_bg: Hsla = brand_fx.mix(motion::clear(p.overlay_hover), p.overlay_hover);
        let brand = div()
            .flex()
            .flex_none()
            .items_center()
            .px(px(8.))
            .pb(px(4.))
            .pt(px(if super::TRAFFIC_LIGHTS { 56. } else { 8. }))
            .child(
                div()
                    .id("sidebar_brand")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(8.))
                    .p(px(6.))
                    .pl(px(8.))
                    .bg(brand_bg)
                    .opacity(brand_fx.press_opacity())
                    .cursor_pointer()
                    // Hide the sidebar's background drag surface under the
                    // brand button: the button stays clickable and only the
                    // empty header padding around it drags the window.
                    .occlude()
                    .on_hover(brand_feel.on_hover())
                    .on_mouse_down(MouseButton::Left, brand_feel.on_down())
                    .on_mouse_up(MouseButton::Left, brand_feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, brand_feel.on_up())
                    .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                        this.new_chat(cx);
                        this.focus_composer(window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .text_color(p.ink)
                            .child(logo),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("z")
                            .child("Work"),
                    ),
            );

        // Main navigation: New chat, Home, Motes (with Crew nested under it),
        // Inbox; then a collapsible Workspace group for Notes, Meetings and
        // Tasks (plus Mail / Finance when they are enabled).
        type NavItem = (&'static str, &'static str, IconName, Option<String>, bool, Option<u64>, bool, NavClick);
        let primary_items: Vec<NavItem> = vec![
            (
                "nav_new_chat",
                "New chat",
                IconName::SquarePen,
                Some(shortcuts::hint(shortcuts::NEW_CHAT)),
                self.view == View::Chat && self.active_chat_id.is_none(),
                None,
                false,
                NavClick::NewChat,
            ),
            ("nav_home", "Home", IconName::House, None, self.view == View::Today, None, false, NavClick::View(View::Today)),
            ("nav_motes", "Motes", IconName::Orbit, None, self.view == View::Motes, None, false, NavClick::View(View::Motes)),
            ("nav_crew", "Crew", IconName::Bot, None, self.view == View::Crew, None, true, NavClick::View(View::Crew)),
            (
                "nav_inbox",
                "Inbox",
                IconName::Inbox,
                None,
                self.view == View::Inbox,
                Some(unread_count(self)),
                false,
                NavClick::View(View::Inbox),
            ),
        ];
        let mut workspace_items: Vec<NavItem> = vec![
            ("nav_notes", "Notes", IconName::NotebookPen, None, self.view == View::Notes, None, true, NavClick::View(View::Notes)),
            ("nav_meetings", "Meetings", IconName::AudioLines, None, self.view == View::Meetings, None, true, NavClick::View(View::Meetings)),
            ("nav_scheduled", "Tasks", IconName::ListChecks, None, self.view == View::Scheduled, None, true, NavClick::View(View::Scheduled)),
        ];
        if crate::ui::views::MAIL_VISIBLE {
            workspace_items.push(("nav_mail", "Mail", IconName::Mail, None, self.view == View::Mail, None, true, NavClick::View(View::Mail)));
        }
        if crate::ui::views::finance_visible(self) {
            workspace_items.push(("nav_finance", "Finance", IconName::ChartLine, None, self.view == View::Finance, None, true, NavClick::View(View::Finance)));
        }

        let primary_glide = Glide::new("sidebar.nav.glide", window, cx);
        let primary_active = primary_items.iter().position(|r| r.4);
        let primary_hl = primary_glide.highlight(
            |i| i as f32 * (ROW_H + NAV_GAP),
            primary_active,
            ROW_H,
            &p,
            window,
            cx,
        );
        let mut primary_list = div().relative().flex().flex_col().gap(px(NAV_GAP)).child(primary_hl);
        for (idx, (id, label, icon, shortcut, active, badge, nested, click)) in primary_items.into_iter().enumerate() {
            primary_list = primary_list.child(self.nav_row(
                id, label, icon, shortcut, active, badge, &primary_glide, idx, nested, click, &p, window, cx,
            ));
        }

        // Workspace header folds the group; the choice is remembered.
        let workspace_open = self.workspace_open;
        let ws_feel = Feel::new(motion::key("sidebar.workspace", "toggle"), window, cx);
        let ws_fx = ws_feel.sample(window, cx);
        let ws_fg: Rgba = motion::mix_rgb(p.ink_muted, p.ink, ws_fx.hover);
        let workspace_header = div()
            .id("nav_workspace_toggle")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .w_full()
            .h(px(ROW_H))
            .px(px(8.))
            .rounded(px(6.))
            .bg(motion::mix(motion::clear(p.overlay_hover), p.overlay_hover, ws_fx.hover))
            .opacity(ws_fx.press_opacity())
            .cursor_pointer()
            .occlude()
            .on_hover(ws_feel.on_hover())
            .on_mouse_down(MouseButton::Left, ws_feel.on_down())
            .on_mouse_up(MouseButton::Left, ws_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, ws_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.set_workspace_open(!this.workspace_open, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ws_fg)
                    .whitespace_nowrap()
                    .child("Workspace"),
            )
            .child(widgets::icon(
                if workspace_open { IconName::ChevronDown } else { IconName::ChevronRight },
                p.ink_faint,
                14.,
            ));

        let mut nav_col = div().flex().flex_col().w_full().gap(px(NAV_GAP)).child(primary_list).child(workspace_header);
        if workspace_open {
            let ws_glide = Glide::new("sidebar.workspace.glide", window, cx);
            let ws_active = workspace_items.iter().position(|r| r.4);
            let ws_hl = ws_glide.highlight(
                |i| i as f32 * (ROW_H + NAV_GAP),
                ws_active,
                ROW_H,
                &p,
                window,
                cx,
            );
            let mut ws_list = div().relative().flex().flex_col().gap(px(NAV_GAP)).child(ws_hl);
            for (idx, (id, label, icon, shortcut, active, badge, nested, click)) in workspace_items.into_iter().enumerate() {
                ws_list = ws_list.child(self.nav_row(
                    id, label, icon, shortcut, active, badge, &ws_glide, idx, nested, click, &p, window, cx,
                ));
            }
            nav_col = nav_col.child(ws_list);
        }
        let nav = div().flex().flex_none().flex_col().px(px(8.)).pt(px(12.)).pb(px(8.)).child(nav_col);

        // ---- Scrollable area: Projects + chat buckets ----

        // Projects: starred first then most recent activity (project edits or
        // any of its chats); Folder 16 + trailing ChevronRight 14. When the
        // section is expanded every project is listed as a folder with its
        // chats nested underneath, and filed chats leave the recents buckets.
        let all_projects = self.projects.get("projects").and_then(Value::as_array).cloned().unwrap_or_default();
        let projects = recent_projects(&all_projects, &self.chat_summaries);
        let project_names: HashMap<String, String> = all_projects
            .iter()
            .filter_map(|proj| {
                let id = proj.get("id").and_then(Value::as_str)?.to_string();
                let name = proj.get("name").and_then(Value::as_str).unwrap_or("Project").to_string();
                Some((id, name))
            })
            .collect();
        let shown_projects: Vec<(String, String)> = projects.clone();
        let all_projects_active = self.view == View::Projects;
        let expanded = self.projects_expanded;

        // Projects: a single folder icon toggles the dropdown; the project
        // list opens directly underneath it.
        let toggle_feel = Feel::new(motion::key("sidebar.projects", "toggle"), window, cx);
        let toggle_fx = toggle_feel.sample(window, cx);
        let toggle_bg = motion::mix(
            // Open, "All projects" right below carries the highlight.
            if all_projects_active && !expanded {
                p.overlay_selected
            } else {
                motion::clear(p.overlay_hover)
            },
            p.overlay_hover,
            toggle_fx.hover,
        );
        let toggle_fg: Rgba = motion::mix_rgb(
            if all_projects_active && !expanded {
                p.ink
            } else {
                p.ink_muted
            },
            p.ink,
            toggle_fx.hover,
        );
        let folder_active = all_projects_active && !expanded;
        let folder = div()
            .id("projects_toggle")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .h(px(ROW_H))
            .px(px(8.))
            .rounded(px(6.))
            .bg(toggle_bg)
            .opacity(toggle_fx.press_opacity())
            .cursor_pointer()
            .occlude()
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                this.forward_sidebar_scroll(ev, window, cx);
            }))
            .on_hover(toggle_feel.on_hover())
            .on_mouse_down(MouseButton::Left, toggle_feel.on_down())
            .on_mouse_up(MouseButton::Left, toggle_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, toggle_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.set_projects_expanded(!this.projects_expanded, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .child(widgets::icon(
                        if expanded {
                            IconName::FolderOpen
                        } else {
                            IconName::Folder
                        },
                        toggle_fg,
                        16.,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_weight(if folder_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(toggle_fg)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child("Projects"),
            );
        let header = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .h(px(32.))
            .child(folder);

        let mut projects_section = div()
            .flex()
            .flex_col()
            .flex_none()
            .px(px(8.))
            .pt(px(8.))
            .child(header);

        let start_with_dialog = projects.is_empty();
        if expanded {
            let mut proj_list = div().flex().flex_col().gap(px(1.)).mt(px(4.)).px(px(4.));
            for (pid, name) in shown_projects.iter() {
                proj_list = proj_list.child(self.project_row(pid, name, &p, window, cx));
                let mut kids: Vec<&ChatSummaryUi> = self
                    .chat_summaries
                    .iter()
                    .filter(|c| c.project_id == *pid)
                    .collect();
                kids.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                for c in kids {
                    proj_list = proj_list.child(self.project_chat_row(c, &p, window, cx));
                }
            }
            proj_list = proj_list.child(self.project_row_custom(
                "sidebar_all_projects",
                motion::key("sidebar.all_projects", "row"),
                IconName::FolderOpen,
                if projects.is_empty() { "Start a project" } else { "All projects" },
                all_projects_active && self.active_project.is_none(),
                None,
                None,
                &p,
                window,
                cx,
                move |this, window, cx| {
                    this.open_view(View::Projects, window, cx);
                    if start_with_dialog {
                        this.open_new_project(window, cx);
                    }
                },
            ));
            projects_section = projects_section.child(
                proj_list.with_animation(
                    "projects_dropdown_in",
                    Animation::new(Duration::from_millis(160)).with_easing(motion::ease_smooth),
                    |el, d| el.opacity(d).mt(px(4.0 - 3.0 * (1.0 - d))),
                ),
            );
        }

        // Chats: Today (same local day) / This week (rolling 7A-24h) / Earlier,
        // newest first, each rendered only when non-empty. Chats filed in a
        // project live inside that folder above, not in the recents buckets.
        let known_projects: std::collections::HashSet<&str> = all_projects
            .iter()
            .filter_map(|proj| proj.get("id").and_then(Value::as_str))
            .collect();
        let unfiled: Vec<ChatSummaryUi> = self
            .chat_summaries
            .iter()
            .filter(|c| c.project_id.is_empty() || !known_projects.contains(c.project_id.as_str()))
            .cloned()
            .collect();
        let (today, week, earlier) = bucket_chats(&unfiled);
        let mut chats_section = div().flex().flex_col().px(px(8.)).pt(px(8.)).pb(px(12.));
        let mut first_bucket = true;
        for (key, label, items) in [("today", "Today", today), ("week", "This week", week), ("earlier", "Earlier", earlier)] {
            if items.is_empty() {
                continue;
            }
            let glide = Glide::new(format!("sidebar.chats.{key}.glide"), window, cx);
            let active_idx = items.iter().position(|c| chat_is_active(self, c));
            let hl = glide.highlight(|i| i as f32 * CHAT_H, active_idx, CHAT_H, &p, window, cx);
            let mut list = div().relative().flex().flex_col().mt(px(4.)).child(hl);
            for (idx, c) in items.iter().enumerate() {
                list = list.child(self.chat_row(c, Some((&glide, idx)), &project_names, &p, window, cx));
            }
            chats_section = chats_section.child(
                div()
                    .flex()
                    .flex_col()
                    .when(first_bucket, |d| d.mt(px(4.)))
                    .when(!first_bucket, |d| d.mt(px(12.)))
                    .child(section_label_row(label, None, &p))
                    .child(list),
            );
            first_bucket = false;
        }
        if self.chat_summaries.is_empty() {
            chats_section = chats_section.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(px(4.))
                    .mt(px(24.))
                    .px(px(8.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(p.ink_faint)
                    .child("No chats yet. Press")
                    .child(widgets::kbd(shortcuts::hint(shortcuts::NEW_CHAT), &p))
                    .child("to start."),
            );
        }

        let scroll = div()
            .id("sidebar_scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .child(projects_section)
            .child(chats_section);

        // Account footer: wrapper `border-t border-edge-muted px-2 py-2`; row
        // `press flex items-center gap-2.5 rounded-md px-2 py-1.5 text-[13px]`.
        let (display, _sub, initials_text) = self.account_identity();
        let acct_feel = Feel::new(motion::key("sidebar.account", "row"), window, cx);
        let acct_fx = acct_feel.sample(window, cx);
        let acct_bg = motion::mix(
            motion::mix(motion::clear(p.overlay_hover), p.overlay_hover, acct_fx.hover),
            p.overlay_selected,
            acct_fx.press,
        );
        let acct_fg: Rgba = motion::mix_rgb(
            if self.account_menu_open || self.view == View::Settings { p.ink } else { p.ink_muted },
            p.ink,
            acct_fx.hover,
        );
        let footer = div()
            .flex()
            .flex_none()
            .flex_col()
            .border_t_1()
            .border_color(p.overlay_hairline)
            .px(px(8.))
            .py(px(8.))
            .child(
                div()
                    .id("account_button")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .h(px(32.))
                    .rounded(px(6.))
                    .px(px(8.))
                    .bg(acct_bg)
                    .text_color(acct_fg)
                    .opacity(acct_fx.press_opacity())
                    .cursor_pointer()
                    .occlude()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .on_hover(acct_feel.on_hover())
                    .on_mouse_down(MouseButton::Left, acct_feel.on_down())
                    .on_mouse_up(MouseButton::Left, acct_feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, acct_feel.on_up())
                    .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                        this.account_menu_open = !this.account_menu_open;
                        cx.notify();
                    }))
                    .child(widgets::avatar(
                        self.avatar_file().as_deref(),
                        &initials_text,
                        24.0,
                        &p,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(display),
                    ),
            );

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            // Bottom-most window drag surface: grabbing any empty sidebar area
            // (header padding around the brand button, gaps between sections,
            // footer padding, empty chat-list space) moves the window. Every
            // interactive sidebar control painted above is `.occlude()`d, which
            // hides this hitbox from the mouse over that control, so rows,
            // buttons and the menu keep their clicks and hover on all platforms.
            .child(self.chrome_drag_surface("sidebar_bg_drag", cx))
            .child(brand)
            .child(nav)
            .child(scroll)
            .child(footer)
            .into_any_element()
    }

    /// Identity for the footer row: `settings.profile.name` → account name →
    /// local engine `me.name` (the OS user, as upstream) → "You". Returns
    /// (display name, sub-line, initials).
    pub(crate) fn account_identity(&self) -> (String, String, String) {
        let non_empty = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let profile_name = self.settings.get("profile").and_then(|p| p.get("name")).and_then(non_empty);
        let me_name = self.me.get("name").and_then(non_empty);
        if let Some(u) = &self.user {
            let name = profile_name
                .or_else(|| u.get("name").and_then(non_empty))
                .or_else(|| me_name.clone())
                .or_else(|| u.get("email").and_then(non_empty))
                .unwrap_or_else(|| "You".into());
            let tier = u.get("tier").and_then(Value::as_str).unwrap_or("free");
            let sub = u.get("email").and_then(Value::as_str).unwrap_or("").to_string();
            let sub = if sub.is_empty() { format!("{tier} plan") } else { sub };
            let initials = initials(&name);
            (name, sub, initials)
        } else {
            let name = profile_name.or(me_name).unwrap_or_else(|| "You".into());
            let initials = initials(&name);
            (name, "No cloud account".into(), initials)
        }
    }

    /// Account popover at window level: a click-away backdrop plus the panel
    /// anchored `bottom-full mb-1` above the footer row, 260ms `menu-in`
    /// (opacity 0→1 and a 0.97→1 grow eased with the snap curve).
    ///
    /// Rendered outside the sidebar/footer so its bottom edge sits 4px above
    /// the footer's top border (the border cannot cross the panel), and the
    /// full-window backdrop closes it on any click outside.
    pub(crate) fn account_menu_overlay(
        &self,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let backdrop = div()
            .id("shell_account_menu_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                    this.account_menu_open = false;
                    cx.notify();
                }),
            );
        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .child(backdrop)
            .child(self.account_menu(p, window, cx))
            .into_any_element()
    }

    fn account_menu(&self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        const MENU_W: f32 = 232.0;
        let signed = self.user.is_some();
        let paid = self
            .user
            .as_ref()
            .and_then(|u| u.get("tier"))
            .and_then(Value::as_str)
            .map(|t| t == "pro" || t == "max")
            .unwrap_or(false);
        let mut menu = div()
            .absolute()
            .left(px(8.))
            .bottom(px(44.))
            .w(px(MENU_W))
            .flex()
            .flex_col()
            .p(px(4.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow_lg()
            // Panel chrome (4px padding) must not fall through to the sidebar
            // background drag surface underneath while the menu is open.
            .occlude()
            .child(self.menu_item(
                "acct_settings",
                IconName::Settings,
                p.ink_muted,
                "Settings",
                Some(shortcuts::hint(shortcuts::SETTINGS)),
                p,
                window,
                cx,
                AccountAction::Settings(SettingsTab::General),
            ));
        if paid {
            menu = menu.child(self.menu_item(
                "acct_plan",
                IconName::CreditCard,
                p.ink_muted,
                "Plan & billing",
                None,
                p,
                window,
                cx,
                AccountAction::Plan,
            ));
        } else {
            menu = menu.child(self.menu_item(
                "acct_plan",
                IconName::Sparkles,
                p.accent,
                "Upgrade plan",
                None,
                p,
                window,
                cx,
                AccountAction::Plan,
            ));
        }
        menu = menu
            .child(self.menu_item(
                "acct_usage",
                IconName::ChartLine,
                p.ink_muted,
                "Usage",
                None,
                p,
                window,
                cx,
                AccountAction::Settings(SettingsTab::Usage),
            ))
            .child(self.menu_item(
                "acct_keys",
                IconName::Keyboard,
                p.ink_muted,
                "Keyboard shortcuts",
                Some(shortcuts::hint(shortcuts::SHORTCUTS)),
                p,
                window,
                cx,
                AccountAction::Shortcuts,
            ))
            .child(self.menu_item(
                "acct_help",
                IconName::LifeBuoy,
                p.ink_muted,
                "Help & about",
                None,
                p,
                window,
                cx,
                AccountAction::Settings(SettingsTab::About),
            ))
            .child(div().flex_none().h(px(1.)).bg(p.line).my(px(4.)));
        // Upstream only shows Sign out when signed in; the local "Sign in" row
        // is an intentional local-mode addition.
        menu = menu.child(self.menu_item(
            "acct_signout",
            if signed { IconName::LogOut } else { IconName::LogIn },
            p.ink_muted,
            if signed { "Sign out" } else { "Sign in" },
            None,
            p,
            window,
            cx,
            AccountAction::SignOut,
        ));
        menu.with_animation(
            "sidebar.account.menu_in",
            Animation::new(motion::DUR_MENU).with_easing(motion::ease_snap),
            |el, d| {
                let grow = 1.0 - d;
                el.opacity(d)
                    .left(px(8.0 + 3.5 * grow))
                    .bottom(px(44.0 - 2.0 * grow))
                    .w(px(MENU_W - 7.0 * grow))
            },
        )
        .into_any_element()
    }

    /// Menu row: `press flex w-full items-center gap-2 rounded-lg px-2.5 py-2
    /// text-left text-[12.5px] text-ink`; icon 14; shortcut mono 10.5 faint.
    #[allow(clippy::too_many_arguments)]
    fn menu_item(
        &self,
        id: &'static str,
        icon: IconName,
        icon_color: Rgba,
        label: &'static str,
        shortcut: Option<String>,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Root>,
        action: AccountAction,
    ) -> AnyElement {
        let feel = Feel::new(motion::key("sidebar.menu", id), window, cx);
        let fx = feel.sample(window, cx);
        let bg = motion::mix(
            motion::mix(motion::clear(p.overlay_hover), p.overlay_hover, fx.hover),
            p.overlay_selected,
            fx.press,
        );
        let mut el = div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .w_full()
            .h(px(34.))
            .px(px(10.))
            .rounded(px(8.))
            .bg(bg)
            .opacity(fx.press_opacity())
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(p.ink)
            .cursor_pointer()
            .occlude()
            .on_hover(feel.on_hover())
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                this.account_menu_open = false;
                match action {
                    AccountAction::Settings(tab) => {
                        this.settings_tab = tab;
                        this.open_view(View::Settings, window, cx);
                    }
                    AccountAction::Plan => {
                        this.settings_tab = SettingsTab::Usage;
                        this.open_view(View::Settings, window, cx);
                    }
                    AccountAction::Shortcuts => this.shortcuts_open = true,
                    AccountAction::SignOut => this.sign_out(cx),
                }
                cx.notify();
            }))
            .child(widgets::icon(icon, icon_color, 14.))
            .child(div().flex_1().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child(label.to_string()));
        if let Some(sc) = shortcut {
            el = el.child(
                div()
                    .flex_none()
                    .font_family("Consolas")
                    .text_size(px(10.5))
                    .line_height(px(14.))
                    .text_color(p.ink_faint)
                    .child(sc),
            );
        }
        el.into_any_element()
    }

    /// Collapsed sidebar: an icon-only rail with the same destinations as the
    /// full sidebar. Active rows keep the subtle selected fill; badges and the
    /// Motes face stay visible so state reads at a glance.
    pub(crate) fn render_sidebar_rail(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let logo_path = if p.is_dark { "brand/zwork-paper.svg" } else { "brand/zwork-ink.svg" };
        let brand_feel = Feel::new(motion::key("sidebar.rail.brand", "row"), window, cx);
        let brand_fx = brand_feel.sample(window, cx);
        let brand_bg: Hsla = brand_fx.mix(motion::clear(p.overlay_hover), p.overlay_hover);
        let logo = svg().path(logo_path).flex_shrink_0().size(px(24.)).text_color(p.ink);
        let brand = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w_full()
            .pt(px(if super::TRAFFIC_LIGHTS { 56. } else { 8. }))
            .pb(px(4.))
            .child(
                div()
                    .id("sidebar_rail_brand")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .rounded(px(8.))
                    .bg(brand_bg)
                    .opacity(brand_fx.press_opacity())
                    .cursor_pointer()
                    .occlude()
                    .on_hover(brand_feel.on_hover())
                    .on_mouse_down(MouseButton::Left, brand_feel.on_down())
                    .on_mouse_up(MouseButton::Left, brand_feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, brand_feel.on_up())
                    .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                        this.new_chat(cx);
                        this.focus_composer(window, cx);
                    }))
                    .child(logo),
            );

        let mut items: Vec<(&'static str, IconName, bool, NavClick)> = vec![
            ("nav_new_chat", IconName::SquarePen, self.view == View::Chat && self.active_chat_id.is_none(), NavClick::NewChat),
            ("nav_home", IconName::House, self.view == View::Today, NavClick::View(View::Today)),
            ("nav_motes", IconName::Orbit, self.view == View::Motes, NavClick::View(View::Motes)),
            ("nav_crew", IconName::Bot, self.view == View::Crew, NavClick::View(View::Crew)),
            ("nav_inbox", IconName::Inbox, self.view == View::Inbox, NavClick::View(View::Inbox)),
            ("nav_notes", IconName::NotebookPen, self.view == View::Notes, NavClick::View(View::Notes)),
            ("nav_meetings", IconName::AudioLines, self.view == View::Meetings, NavClick::View(View::Meetings)),
            ("nav_scheduled", IconName::ListChecks, self.view == View::Scheduled, NavClick::View(View::Scheduled)),
        ];
        if crate::ui::views::MAIL_VISIBLE {
            items.push(("nav_mail", IconName::Mail, self.view == View::Mail, NavClick::View(View::Mail)));
        }
        if crate::ui::views::finance_visible(self) {
            items.push(("nav_finance", IconName::ChartLine, self.view == View::Finance, NavClick::View(View::Finance)));
        }
        let mut list = div().flex().flex_col().items_center().gap(px(NAV_GAP)).w_full().pt(px(8.));
        for (id, icon, active, click) in items {
            // Extra breathing room before the Workspace icons, with no divider line.
            if id == "nav_notes" {
                list = list.child(div().flex_none().h(px(6.)));
            }
            let badge = if id == "nav_inbox" { unread_count(self) } else { 0 };
            let dot = badge > 0
                || (id == "nav_motes" && (self.mote_notice_pending() || self.any_mote_working()));
            list = list.child(self.rail_row(id, icon, active, dot, click, &p, window, cx));
        }

        let (_, _, initials_text) = self.account_identity();
        let acct_feel = Feel::new(motion::key("sidebar.rail.account", "row"), window, cx);
        let acct_fx = acct_feel.sample(window, cx);
        let acct_bg = motion::mix(
            if self.account_menu_open { p.overlay_selected } else { motion::clear(p.overlay_hover) },
            p.overlay_selected,
            acct_fx.press,
        );
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w_full()
            .py(px(8.))
            .child(
                div()
                    .id("account_button_rail")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .rounded(px(8.))
                    .bg(acct_bg)
                    .opacity(acct_fx.press_opacity())
                    .cursor_pointer()
                    .occlude()
                    .on_hover(acct_feel.on_hover())
                    .on_mouse_down(MouseButton::Left, acct_feel.on_down())
                    .on_mouse_up(MouseButton::Left, acct_feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, acct_feel.on_up())
                    .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                        this.account_menu_open = !this.account_menu_open;
                        cx.notify();
                    }))
                    .child(widgets::avatar(self.avatar_file().as_deref(), &initials_text, 24.0, &p)),
            );

        div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .h_full()
            .child(self.chrome_drag_surface("sidebar_rail_drag", cx))
            .child(brand)
            .child(div().flex_1().min_h(px(0.)).w_full().overflow_hidden().child(list))
            .child(footer)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn rail_row(
        &self,
        id: &'static str,
        icon_name: IconName,
        active: bool,
        dot: bool,
        click: NavClick,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feel = Feel::new(motion::key("sidebar.rail.nav", id), window, cx);
        let fx = feel.sample(window, cx);
        let fg: Rgba = motion::mix_rgb(if active { p.ink } else { p.ink_muted }, p.ink, fx.hover);
        let icon_el: AnyElement = if id == "nav_motes" {
            let m = self.current_mote();
            let look = m
                .as_ref()
                .and_then(|m| m.get("look"))
                .and_then(Value::as_str)
                .unwrap_or("aurora")
                .to_string();
            let paused = m
                .as_ref()
                .and_then(|m| m.get("paused"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            crate::ui::motes::mote_face_glyph(&look, 16.0, paused)
        } else {
            widgets::icon(icon_name, fg, 14.)
        };
        div()
            .id(id)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .w(px(36.))
            .h(px(ROW_H))
            .rounded(px(8.))
            .bg(motion::mix(
                if active { p.overlay_selected } else { motion::clear(p.overlay_hover) },
                p.overlay_selected,
                fx.press,
            ))
            .opacity(fx.press_opacity())
            .cursor_pointer()
            .occlude()
            .on_hover(feel.on_hover())
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| match click {
                NavClick::NewChat => {
                    this.new_chat(cx);
                    this.focus_composer(window, cx);
                }
                NavClick::View(view) => this.open_view(view, window, cx),
            }))
            .child(icon_el)
            .when(dot, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(5.))
                        .right(px(8.))
                        .size(px(5.))
                        .rounded_full()
                        .bg(p.accent),
                )
            })
            .into_any_element()
    }

    /// Main navigation row: `press group flex w-full items-center gap-2.5
    /// rounded-md px-2 py-1.5 text-[13px] text-ink-muted hover:text-ink`; icon
    /// slot 20px with a 16px icon; active `bg-state-selected font-semibold
    /// text-ink`; shortcut mono 10.5 ink-faint; badge accent/15.
    #[allow(clippy::too_many_arguments)]
    fn nav_row(
        &self,
        id: &'static str,
        label: &'static str,
        icon_name: IconName,
        shortcut: Option<String>,
        active: bool,
        badge: Option<u64>,
        glide: &Glide,
        idx: usize,
        nested: bool,
        click: NavClick,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feel = Feel::new(motion::key("sidebar.nav", id), window, cx);
        let fx = feel.sample(window, cx);
        let glide_listener = glide.listener(idx);
        let on_hover = feel.on_hover_with(move |h, w, cx| glide_listener(h, w, cx));
        let fg: Rgba = motion::mix_rgb(if active { p.ink } else { p.ink_muted }, p.ink, fx.hover);
        let icon_fg: Rgba = motion::mix_rgb(p.ink_muted, p.ink, fx.hover);
        // Motes gets its own little visi face as the nav mark so the sidebar,
        // chat bubbles and live Mote face all share one icon.
        let icon_el: AnyElement = if id == "nav_motes" {
            let m = self.current_mote();
            let look = m
                .as_ref()
                .and_then(|m| m.get("look"))
                .and_then(Value::as_str)
                .unwrap_or("aurora")
                .to_string();
            let paused = m
                .as_ref()
                .and_then(|m| m.get("paused"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            crate::ui::motes::mote_face_glyph(&look, 16.0, paused)
        } else {
            widgets::icon(icon_name, icon_fg, 14.)
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .h(px(ROW_H))
            .rounded(px(6.))
            .pl(px(if nested { 20. } else { 8. }))
            .pr(px(8.))
            .bg(motion::mix(
                if active { p.overlay_selected } else { motion::clear(p.overlay_hover) },
                p.overlay_selected,
                fx.press,
            ))
            .opacity(fx.press_opacity())
            .cursor_pointer()
            .occlude()
            .on_hover(on_hover)
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| match click {
                NavClick::NewChat => {
                    this.new_chat(cx);
                    this.focus_composer(window, cx);
                }
                NavClick::View(view) => this.open_view(view, window, cx),
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(18.))
                    .child(icon_el),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(fg)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            )
            .when(id == "nav_motes" && self.mote_notice_pending(), |d| {
                // Static dot when a mote's chat finished in the background.
                d.child(
                    div()
                        .flex_none()
                        .mr(px(4.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(p.accent.opacity(0.6)),
                )
            })
            .when(id == "nav_motes" && self.any_mote_working(), |d| {
                // Pulsing dot while a mote is working on a background job.
                d.child(
                    div()
                        .flex_none()
                        .mr(px(4.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(p.accent)
                        .with_animation(
                            "mote_nav_working_dot",
                            Animation::new(Duration::from_millis(1100))
                                .repeat_synced()
                                .with_easing(|t| t),
                            |d: Div, t| {
                                let s = (t * std::f32::consts::TAU - std::f32::consts::PI).cos();
                                d.opacity(0.35 + 0.55 * (0.5 - 0.5 * s))
                            },
                        ),
                )
            })
            .when_some(badge.filter(|b| *b > 0), |d, b| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(6.))
                        .rounded_full()
                        .bg(p.accent.opacity(0.15))
                        .text_size(px(10.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.accent)
                        .child(if b > 99 { "99+".to_string() } else { b.to_string() }),
                )
            })
            .when_some(shortcut.filter(|_| badge.map(|b| b == 0).unwrap_or(true)), |d, sc| {
                d.child(
                    div()
                        .flex_none()
                        .font_family("Consolas")
                        .text_size(px(10.5))
                        .line_height(px(14.))
                        .text_color(p.ink_faint)
                        // Revealed on hover only, so the resting sidebar stays quiet.
                        .opacity(fx.hover)
                        .child(sc),
                )
            })
            .into_any_element()
    }

    /// Project row: SidebarButton small (12.5px, Folder 16, trailing
    /// ChevronRight 14 ink-faint). Opens the project's page.
    fn project_row(
        &self,
        project_id: &str,
        name: &str,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id: SharedString = format!("sidebar_proj_{project_id}").into();
        let pid = project_id.to_string();
        self.project_row_custom(
            id.clone(),
            motion::key("sidebar.proj", project_id.to_string()),
            IconName::Folder,
            name.to_string(),
            self.view == View::Projects && self.active_project.as_deref() == Some(project_id),
            Some(IconName::ChevronRight),
            None,
            p,
            window,
            cx,
            move |this, window, cx| {
                this.open_project(&pid, window, cx);
            },
        )
    }

    /// A chat nested under its project folder in the sidebar tree: no icon,
    /// text aligned with the folder label above it (pl-38), 28px tall, opens
    /// the chat directly. Active chat gets the selected pill + semibold ink.
    fn project_chat_row(
        &self,
        c: &ChatSummaryUi,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = chat_is_active(self, c);
        let title = if c.title.trim().is_empty() { "New chat".to_string() } else { c.title.clone() };
        let chat_id = c.id.clone();
        let feel = Feel::new(motion::key("sidebar.proj_chat", c.id.clone()), window, cx);
        let fx = feel.sample(window, cx);
        let fg: Rgba = motion::mix_rgb(if active { p.ink } else { p.ink_muted }, p.ink, fx.hover);
        let bg = motion::mix(
            if active { p.overlay_selected } else { motion::clear(p.overlay_hover) },
            p.overlay_selected,
            fx.press,
        );
        let more_btn = self.chat_more_btn(&c.id, &feel, fx.hovered, 0., p, window, cx);
        div()
            .id(SharedString::from(format!("proj_chat_{}", c.id)))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(px(28.))
            .rounded(px(6.))
            .pr(px(28.))
            .bg(bg)
            .opacity(fx.press_opacity())
            .occlude()
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                this.forward_sidebar_scroll(ev, window, cx);
            }))
            .on_hover(feel.on_hover())
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .child(
                div()
                    .id(SharedString::from(format!("proj_chat_open_{}", c.id)))
                    .flex_1()
                    .pl(px(38.))
                    .py(px(5.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                        this.open_chat(&chat_id, window, cx);
                    }))
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .text_color(fg)
                    .child(title),
            )
            .when(self.chat_finished_notice(&c.id), |d| {
                // Static "finished in the background" dot — no animation.
                d.child(
                    div()
                        .flex_none()
                        .ml(px(6.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(p.accent.opacity(0.6)),
                )
            })
            .child(more_btn)
            .into_any_element()
    }

    /// Small SidebarButton with the optional group Glide: 12.5px, 20px icon
    /// slot (16px icon), fixed 32px height, optional trailing chevron.
    #[allow(clippy::too_many_arguments)]
    fn project_row_custom<F>(
        &self,
        id: impl Into<ElementId>,
        scope: ElementId,
        icon_name: IconName,
        label: impl Into<SharedString>,
        active: bool,
        trailing: Option<IconName>,
        glide: Option<(&Glide, usize)>,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: F,
    ) -> AnyElement
    where
        F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    {
        let label: SharedString = label.into();
        let feel = Feel::new(scope, window, cx);
        let fx = feel.sample(window, cx);
        let on_hover: Box<dyn Fn(&bool, &mut Window, &mut App)> = match glide {
            Some((g, idx)) => {
                let g_listener = g.listener(idx);
                Box::new(feel.on_hover_with(move |h, w, cx| g_listener(h, w, cx)))
            }
            None => Box::new(feel.on_hover()),
        };
        let fg: Rgba = motion::mix_rgb(if active { p.ink } else { p.ink_muted }, p.ink, fx.hover);
        let icon_fg: Rgba = motion::mix_rgb(p.ink_muted, p.ink, fx.hover);
        let mut row = div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(10.))
            .w_full()
            .h(px(ROW_H))
            .rounded(px(6.))
            .px(px(8.))
            .bg(motion::mix(
                if active { p.overlay_selected } else { motion::clear(p.overlay_hover) },
                p.overlay_selected,
                fx.press,
            ))
            .opacity(fx.press_opacity())
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(fg)
            .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
            .cursor_pointer()
            .occlude()
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                this.forward_sidebar_scroll(ev, window, cx);
            }))
            .on_hover(on_hover)
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .child(widgets::icon(icon_name, icon_fg, 16.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            );
        if let Some(t) = trailing {
            row = row.child(widgets::icon(t, p.ink_faint, 14.));
        }
        row.into_any_element()
    }

    /// The ellipsis that opens a chat's row menu, at the right end of its row.
    #[allow(clippy::too_many_arguments)]
    fn chat_more_btn(
        &self,
        chat_id: &str,
        feel: &Feel,
        hovered: bool,
        top: f32,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let menu_entity = chat_menu_entity(window, cx);
        let menu_open = menu_entity.read(cx).as_ref().map(|m| m.chat_id == chat_id).unwrap_or(false);
        // Row action: fades in on row hover (CSS `group-hover/item:opacity-100`)
        // and stays visible while its menu is open.
        let actions = feel.tween(
            "actions",
            if hovered || menu_open { 1.0 } else { 0.0 },
            motion::DUR_HOVER,
            window,
            cx,
        );

        // Hover-revealed MoreHorizontal (IconButton sm ghost, 28×28, right 4px).
        let more_feel = Feel::new(motion::key("sidebar.chat_more", chat_id.to_string()), window, cx);
        let more_fx = more_feel.sample(window, cx);
        let more_bg = more_fx.mix(motion::clear(p.overlay_hover), p.overlay_hover);
        let more_fg: Rgba = motion::mix_rgb(p.ink_faint, p.ink, more_fx.hover);
        let open_entity = menu_entity.clone();
        let open_chat_id = chat_id.to_string();
        div()
            .id(SharedString::from(format!("chat_more_{chat_id}")))
            .absolute()
            .right(px(4.))
            .top(px(top))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(6.))
            .bg(more_bg)
            .opacity(actions * more_fx.press_opacity())
            .cursor_pointer()
            .on_hover(more_feel.on_hover())
            .on_mouse_down(MouseButton::Left, more_feel.on_down())
            .on_mouse_down(
                MouseButton::Left,
                move |ev: &MouseDownEvent, _w: &mut Window, cx: &mut App| {
                    let anchor = (ev.position.x.as_f32(), ev.position.y.as_f32());
                    let chat_id = open_chat_id.clone();
                    open_entity.update(cx, |v, cx| {
                        *v = Some(ChatMenuState { chat_id, anchor, confirm_delete: false, picking: false });
                        cx.notify();
                    });
                },
            )
            .on_mouse_up(MouseButton::Left, more_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, more_feel.on_up())
            .child(widgets::icon(IconName::Ellipsis, more_fg, 14.))
            .into_any_element()
    }

    /// Chat row: outer `relative flex items-center rounded-md pr-7` (fixed 30px
    /// tall so the group Glide lines up); open button `flex-1 min-w-0 py-1.5
    /// pl-2 gap-1 12.5px ink-muted hover:text-ink`, active semibold ink with
    /// bg-state-selected; optional project tag pill; hover/focus-revealed
    /// MoreHorizontal (28px, right-1) opening the row menu.
    fn chat_row(
        &self,
        c: &ChatSummaryUi,
        glide: Option<(&Glide, usize)>,
        project_names: &HashMap<String, String>,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = chat_is_active(self, c);
        let finished_notice = self.chat_finished_notice(&c.id);
        let title = if c.title.trim().is_empty() { "New chat".to_string() } else { c.title.clone() };
        let row_id: SharedString = format!("chat_row_{}", c.id).into();
        let open_id: SharedString = format!("chat_open_{}", c.id).into();
        let chat_id = c.id.clone();

        let feel = Feel::new(motion::key("sidebar.chat", c.id.clone()), window, cx);
        let fx = feel.sample(window, cx);
        let on_hover: Box<dyn Fn(&bool, &mut Window, &mut App)> = match glide {
            Some((g, idx)) => {
                let g_listener = g.listener(idx);
                Box::new(feel.on_hover_with(move |h, w, cx| g_listener(h, w, cx)))
            }
            None => Box::new(feel.on_hover()),
        };

        let fg: Rgba = motion::mix_rgb(if active { p.ink } else { p.ink_muted }, p.ink, fx.hover);
        let bg = motion::mix(
            if active { p.overlay_selected } else { motion::clear(p.overlay_selected) },
            p.overlay_selected,
            fx.press,
        );

        // Project tag pill (home pane only): `ml-1 max-w-[76px] truncate
        // rounded-md border border-line px-1.5 text-[10.5px] leading-[17px]
        // text-ink-faint hover:text-ink`.
        let tag: Option<AnyElement> = project_names.get(&c.project_id).map(|proj_name| {
            let tag_feel = Feel::new(motion::key("sidebar.chat_tag", c.id.clone()), window, cx);
            let tag_fx = tag_feel.sample(window, cx);
            let tag_project = c.project_id.clone();
            let tag_fg: Rgba = motion::mix_rgb(p.ink_faint, p.ink, tag_fx.hover);
            div()
                .id(format!("chat_tag_{}", c.id))
                .flex()
                .flex_none()
                .items_center()
                .ml(px(4.))
                .max_w(px(76.))
                .overflow_hidden()
                .rounded(px(6.))
                .border_1()
                .border_color(p.line)
                .px(px(6.))
                .h(px(19.))
                .text_size(px(10.5))
                .line_height(px(17.))
                .text_color(tag_fg)
                .whitespace_nowrap()
                .text_ellipsis()
                .opacity(tag_fx.press_opacity())
                .cursor_pointer()
                .on_hover(tag_feel.on_hover())
                .on_mouse_down(MouseButton::Left, tag_feel.on_down())
                .on_mouse_up(MouseButton::Left, tag_feel.on_up())
                .on_mouse_up_out(MouseButton::Left, tag_feel.on_up())
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                    this.open_project(&tag_project, window, cx);
                }))
                .child(proj_name.clone())
                .into_any_element()
        });

        let more_btn = self.chat_more_btn(&c.id, &feel, fx.hovered, 1., p, window, cx);

        div()
            .id(row_id)
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(px(CHAT_H))
            .rounded(px(6.))
            .pr(px(28.))
            .bg(bg)
            .opacity(fx.press_opacity())
            // Hides the sidebar background drag surface over the whole row;
            // the inner open button / ellipsis / tag are children painted above
            // this hitbox, so they keep their clicks and hover.
            .occlude()
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                this.forward_sidebar_scroll(ev, window, cx);
            }))
            .on_hover(on_hover)
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .child(
                div()
                    .id(open_id)
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .gap(px(8.))
                    .pl(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(fg)
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                        this.open_chat(&chat_id, window, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title),
                    ),
            )
            .when(finished_notice, |d| {
                // Static "finished in the background" dot — no animation.
                d.child(
                    div()
                        .absolute()
                        .right(px(34.))
                        .top(px(0.))
                        .h_full()
                        .flex()
                        .items_center()
                        .child(div().flex_none().size(px(6.)).rounded_full().bg(p.accent.opacity(0.6))),
                )
            })
            .when_some(tag, |d, t| d.child(t))
            .child(more_btn)
            .into_any_element()
    }
}

enum NavClick {
    NewChat,
    View(View),
}

enum AccountAction {
    Settings(SettingsTab),
    Plan,
    Shortcuts,
    SignOut,
}

// ---------------------------------------------------------------------------
// Free helpers
// ---------------------------------------------------------------------------

fn chat_is_active(root: &Root, c: &ChatSummaryUi) -> bool {
    if root.view != View::Chat {
        return false;
    }
    let resolved_active = root.active_chat_id.as_deref().map(|a| root.resolve_chat_key(a));
    resolved_active.as_deref() == Some(c.id.as_str())
}

/// SectionLabel row: `flex h-6 items-center justify-between px-2` with an
/// 11.5px medium ink-muted title and optional trailing action (28×28 hit area).
fn section_label_row(title: &str, action: Option<AnyElement>, p: &Palette) -> Div {
    let mut row = div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(LABEL_H))
        .px(px(8.))
        .child(
            div()
                .text_size(px(11.5))
                .line_height(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink_muted)
                .child(title.to_string()),
        );
    if let Some(action) = action {
        row = row.child(action);
    }
    row
}

fn unread_count(root: &Root) -> u64 {
    if let Some(n) = root.inbox.get("unread_count").and_then(Value::as_u64) {
        return n;
    }
    root.inbox
        .get("items")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|i| !i.get("read").and_then(Value::as_bool).unwrap_or(false)).count() as u64)
        .unwrap_or(0)
}

/// Upstream `initials`: first letter of the first and last name, uppercase.
fn initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().filter(|s| !s.is_empty()).collect();
    let Some(first) = parts.first() else {
        return "?".into();
    };
    let a = first.chars().next().unwrap_or('?');
    match parts.last().and_then(|w| w.chars().next()) {
        Some(b) if parts.len() > 1 => format!("{}{}", a.to_uppercase(), b.to_uppercase()),
        _ => a.to_uppercase().to_string(),
    }
}

fn ts_ms(ts: i64) -> i64 {
    if ts <= 0 {
        0
    } else if ts > 10_000_000_000 {
        ts
    } else {
        ts * 1000
    }
}

/// `useProjectsByRecent`: starred first, then by latest activity — the newer
/// of the project's own `updated_at` and its most recently updated chat.
fn recent_projects(projects: &[Value], summaries: &[ChatSummaryUi]) -> Vec<(String, String)> {
    let mut latest: HashMap<&str, i64> = HashMap::new();
    for c in summaries {
        if c.project_id.is_empty() {
            continue;
        }
        let ms = ts_ms(c.updated_at);
        let entry = latest.entry(c.project_id.as_str()).or_insert(0);
        if ms > *entry {
            *entry = ms;
        }
    }
    let mut list: Vec<(bool, i64, String, String)> = projects
        .iter()
        .filter_map(|proj| {
            let id = proj.get("id").and_then(Value::as_str)?.trim().to_string();
            if id.is_empty() {
                return None;
            }
            let name = proj.get("name").and_then(Value::as_str).unwrap_or("Project").to_string();
            let starred = proj.get("starred").and_then(Value::as_bool).unwrap_or(false);
            let own = proj
                .get("updated_at")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .unwrap_or(0);
            let at = ts_ms(own).max(latest.get(id.as_str()).copied().unwrap_or(0));
            Some((starred, at, id, name))
        })
        .collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    list.into_iter().map(|(_, _, id, name)| (id, name)).collect()
}

/// Chat buckets (store.ts `bucketFor`): same local calendar day → Today;
/// within the rolling last 7×24h → This week; else Earlier. Newest first.
fn bucket_chats(list: &[ChatSummaryUi]) -> (Vec<ChatSummaryUi>, Vec<ChatSummaryUi>, Vec<ChatSummaryUi>) {
    let now = chrono::Local::now();
    let today_start = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .single()
        .map(|d| d.timestamp_millis())
        .unwrap_or(0);
    let now_ms = now.timestamp_millis();
    let week_start = now_ms - 7 * 86_400_000;
    let mut sorted: Vec<&ChatSummaryUi> = list.iter().collect();
    sorted.sort_by(|a, b| ts_ms(b.updated_at).cmp(&ts_ms(a.updated_at)));
    let mut today = Vec::new();
    let mut week = Vec::new();
    let mut earlier = Vec::new();
    for c in sorted {
        let ms = ts_ms(c.updated_at);
        if ms >= today_start {
            today.push(c.clone());
        } else if ms >= week_start {
            week.push(c.clone());
        } else {
            earlier.push(c.clone());
        }
    }
    (today, week, earlier)
}

pub fn rel_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let ms = ts_ms(ts);
    let now = chrono::Utc::now().timestamp_millis();
    let diff = (now - ms).max(0) / 1000;
    if diff < 60 {
        "now".into()
    } else if diff < 3600 {
        format!("{}m", diff / 60)
    } else if diff < 86_400 {
        format!("{}h", diff / 3600)
    } else if diff < 7 * 86_400 {
        format!("{}d", diff / 86_400)
    } else {
        let dt = chrono::DateTime::from_timestamp_millis(ms).unwrap_or_else(chrono::Utc::now);
        dt.with_timezone(&chrono::Local).format("%b %d").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn chat_menu_stays_on_screen() {
        assert_eq!(chat_menu_top(100.0, 560.0, chat_menu_h(true)), 116.0);
        // Every menu, at every row position in the shortest window the app allows (560px).
        for h in [chat_menu_h(false), chat_menu_h(true), project_picker_h(0), project_picker_h(3), project_picker_h(200)] {
            for y in 0..=560 {
                let top = chat_menu_top(y as f32, 560.0, h);
                assert!(top >= 8.0 && top + h <= 560.0, "row at {y}: menu top {top}, height {h}");
            }
        }
    }

    #[test]
    fn chat_menu_grows_with_what_it_shows() {
        // 4 or 5 rows of 34, the rule (9) and the panel's edge (10).
        assert_eq!((chat_menu_h(false), chat_menu_h(true)), (155.0, 189.0));
        // The line that says there are no projects takes one row; a long list stops at 220.
        assert_eq!((project_picker_h(0), project_picker_h(2), project_picker_h(50)), (72.0, 106.0, 230.0));
    }
}
