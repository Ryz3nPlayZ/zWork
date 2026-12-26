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
use crate::ui::motion::{self, Feel, Glide};
use crate::ui::page::{act, quoted, Confirm};
use crate::ui::widgets;

/// Nav / project row height (py-1.5 + 20px icon slot = 32).
const ROW_H: f32 = 32.0;
/// Gap between nav rows (gap-0.5).
const NAV_GAP: f32 = 2.0;
/// Chat row height (py-1.5 + 18px line = 30).
const CHAT_H: f32 = 30.0;
/// SectionLabel height (h-6) and the list's top offset below it.
const LABEL_H: f32 = 24.0;
/// A group chat's row: the title and who wrote last.
const GROUP_H: f32 = 48.0;
/// The most recent projects; the rest are behind "All projects".
const HOME_PROJECTS: usize = 5;
/// One pane of the sidebar; home and a project sit side by side and slide.
const PANE_W: f32 = 248.0;

thread_local! {
    /// The project pane keeps showing the last project while it slides home.
    static SHOWN_PROJECT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static SWIPE: std::cell::RefCell<Swipe> = std::cell::RefCell::new(Swipe::default());
}

/// How far the fingers travel sideways before the panes switch.
const SWIPE_PX: f32 = 40.0;

/// A two-finger sideways swipe on the sidebar (Sidebar.tsx `PaneTrack`): fingers to the left
/// bring the project pane in, to the right go back to all chats. One switch per gesture; the
/// scroll events that keep coming after the fingers lift belong to the same gesture.
#[derive(Default)]
struct Swipe {
    x: f32,
    y: f32,
    last: Option<std::time::Instant>,
    spent: bool,
}

impl Swipe {
    /// `dx`, `dy`: how far the fingers moved (left and up are negative). `Some(true)` asks for the
    /// project pane, `Some(false)` for all chats.
    fn feed(&mut self, dx: f32, dy: f32, now: std::time::Instant, started: bool) -> Option<bool> {
        if started || self.last.is_none_or(|t| now.duration_since(t) > Duration::from_millis(150)) {
            *self = Swipe::default();
        }
        self.last = Some(now);
        self.x += dx;
        self.y += dy.abs();
        if self.spent || self.x.abs() < SWIPE_PX || self.x.abs() < self.y {
            return None;
        }
        self.spent = true;
        Some(self.x < 0.0)
    }
}
// ---------------------------------------------------------------------------
// Chat row menu (window-level overlay; state lives in GPUI keyed state)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub(crate) struct ChatMenuState {
    /// Chat whose row menu is open.
    pub chat_id: String,
    /// Window-space point where the row's ellipsis button was pressed.
    pub anchor: (f32, f32),
    /// "Move to project" was clicked: the menu lists the projects instead.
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
/// A hairline between groups (moving, exporting, deleting): 4px above and below it.
const CHAT_MENU_RULE: f32 = 9.0;
/// "Move to", above the projects.
const CHAT_MENU_TITLE_H: f32 = 28.0;
/// The list of projects scrolls past this (`max-h-[220px]`).
const CHAT_MENU_LIST_MAX: f32 = 220.0;

/// Move, two exports and delete, plus "Remove from …" when the chat is in a project.
fn chat_menu_h(in_project: bool) -> f32 {
    let items = if in_project { 5.0 } else { 4.0 };
    items * CHAT_MENU_ITEM_H + 2.0 * CHAT_MENU_RULE + CHAT_MENU_EDGE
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

        // One highlight slides between the rows under the pointer (React's GlideGroup).
        let glide = Glide::new("shell.chat_menu.glide", window, cx);
        // Where each row starts: 4px padding, rows, and 9px for each divider (1px + 4px either side).
        let h = CHAT_MENU_ITEM_H;
        let mut tops = vec![4.];
        if in_name.is_some() {
            tops.push(4. + h);
        }
        let below = tops.last().copied().unwrap_or(4.) + h + 9.;
        tops.extend([below, below + h, below + 2. * h + 9.]);
        let hl = glide.highlight(|i| tops.get(i).copied().unwrap_or(4.), None, |_| h, p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.));
        let mut item = |id: String, label: String, icon: IconName, color: Rgba, action: ChatMenuAction, slot: Option<usize>| {
            chat_menu_item(menu, &entity, id, label, icon, color, action, slot.map(|i| (&glide, i)), p, window, cx)
        };
        let panel = div()
            .id("shell_chat_menu")
            .on_hover(glide.leave())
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
                .map(|(id, name)| item(format!("shell_chat_menu_to_{id}"), name, IconName::Folder, p.ink, ChatMenuAction::Move(id), None))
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
            let n = if in_name.is_some() { 5 } else { 4 };
            let mut item = |id: &str, label: &str, icon, color, action, at| item(format!("shell_chat_menu_{id}"), label.to_string(), icon, color, action, Some(at));
            panel
                .child(hl)
                .child(item("move", "Move to project", IconName::FolderInput, p.ink, ChatMenuAction::PickProject, 0))
                .children(in_name.map(|name| {
                    item("remove", &format!("Remove from {name}"), IconName::FolderMinus, p.ink, ChatMenuAction::Move(String::new()), 1)
                }))
                .child(div().flex_none().h(px(1.)).bg(p.line).my(px(4.)))
                .child(item("word", "Export to Word", IconName::FileText, p.ink, ChatMenuAction::Export(ExportFormat::Word), n - 3))
                .child(item("pdf", "Export to PDF", IconName::FileText, p.ink, ChatMenuAction::Export(ExportFormat::Pdf), n - 2))
                // Set apart, so the one destructive entry isn't one more export.
                .child(div().flex_none().h(px(1.)).bg(p.line).my(px(4.)))
                .child(item("delete", "Delete chat", IconName::Trash, p.error_text(), ChatMenuAction::Delete, n - 1))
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

/// One row of the chat menu. Asking for the projects keeps the menu open.
#[allow(clippy::too_many_arguments)]
fn chat_menu_item(
    menu: &ChatMenuState,
    entity: &Entity<Option<ChatMenuState>>,
    id: String,
    label: String,
    icon: IconName,
    color: Rgba,
    action: ChatMenuAction,
    glide: Option<(&Glide, usize)>,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let feel = Feel::new(motion::key("shell.chat_menu", id.clone()), window, cx);
    let fx = feel.sample(window, cx);
    // With a sliding highlight under the rows, a row draws no colour of its own (its press dips it).
    let bg = if glide.is_some() {
        Hsla::from(motion::clear(p.overlay_hover))
    } else {
        motion::mix(motion::mix(motion::clear(p.overlay_hover), p.overlay_hover, fx.hover), p.overlay_selected, fx.press)
    };
    let slide = glide.map(|(g, i)| g.enter(i));
    let entity = entity.clone();
    let chat_id = menu.chat_id.clone();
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
        .on_hover(feel.on_hover_with(move |h, w, cx| {
            if let Some(slide) = &slide {
                slide(h, w, cx)
            }
        }))
        .on_mouse_down(MouseButton::Left, feel.on_down())
        .on_mouse_up(MouseButton::Left, feel.on_up())
        .on_mouse_up_out(MouseButton::Left, feel.on_up())
        .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
            entity.update(cx, |v, cx| {
                match v.as_mut() {
                    Some(menu) if pick => menu.picking = true,
                    _ => *v = None,
                }
                cx.notify();
            });
            match &action {
                ChatMenuAction::Export(format) => this.export_chat(&chat_id, *format, cx),
                ChatMenuAction::Move(project) => this.move_chat(&chat_id, project.clone(), cx),
                ChatMenuAction::Delete => {
                    let id = chat_id.clone();
                    let title = this.chat_summaries.iter().find(|c| c.id == id).map_or("this chat".into(), |c| quoted(&c.title));
                    let question = Confirm {
                        title: format!("Delete {title}?").into(),
                        body: "Its messages are removed for good.".into(),
                        keep: "Keep chat".into(),
                        confirm: "Delete chat".into(),
                        action: act(move |this, _, cx| this.delete_chat(&id, cx)),
                    };
                    this.ask(question, cx)
                }
                ChatMenuAction::PickProject => cx.notify(),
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
        self.sidebar_swipe(ev, window, cx);
        let delta = ev.delta.pixel_delta(window.line_height());
        let handle = if self.sidebar_project.is_some() { &self.sidebar_project_scroll } else { &self.sidebar_scroll };
        let max = handle.max_offset();
        let cur = handle.offset();
        let limit = max.y.max(px(0.0));
        let next_y = (cur.y + delta.y).clamp(-limit, px(0.0));
        if next_y != cur.y {
            handle.set_offset(point(cur.x, next_y));
            cx.notify();
        }
    }

    /// A two-finger sideways swipe anywhere on the sidebar switches between all chats and the
    /// project last shown, as in the main app.
    fn sidebar_swipe(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let d = ev.delta.pixel_delta(window.line_height());
        let started = ev.touch_phase == TouchPhase::Started;
        let Some(to_project) = SWIPE.with_borrow_mut(|s| s.feed(f32::from(d.x), f32::from(d.y), std::time::Instant::now(), started)) else {
            return;
        };
        let known = |id: &String| {
            let list = self.projects.get("projects").and_then(Value::as_array);
            list.is_some_and(|l| l.iter().any(|p| p.get("id").and_then(Value::as_str) == Some(id.as_str())))
        };
        let target = if to_project { SHOWN_PROJECT.with(|s| s.borrow().clone()).filter(known) } else { None };
        if to_project && target.is_none() || target == self.sidebar_project {
            return;
        }
        self.sidebar_project = target;
        cx.notify();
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

        // Main navigation: New chat, Home, Motes, Inbox, Notes, Scheduled. One
        // Glide highlight slides between rows (container `px-2 pt-4 pb-2 gap-0.5`).
        let nav_glide = Glide::new("sidebar.nav.glide", window, cx);
        type NavItem = (&'static str, &'static str, IconName, Option<String>, bool, Option<u64>);
        let mut nav_items: Vec<NavItem> = vec![
            (
                "nav_new_chat",
                "New chat",
                IconName::SquarePen,
                Some(shortcuts::hint(shortcuts::NEW_CHAT)),
                self.view == View::Chat && self.active_chat_id.is_none(),
                None,
            ),
            ("nav_home", "Home", IconName::House, None, self.view == View::Today, None),
            ("nav_motes", "Motes", IconName::Orbit, None, self.view == View::Motes, None),
            (
                "nav_inbox",
                "Inbox",
                IconName::Inbox,
                None,
                self.view == View::Inbox,
                Some(unread_count(self)),
            ),
            ("nav_notes", "Notes", IconName::NotebookPen, None, self.view == View::Notes, None),
            ("nav_meetings", "Meetings", IconName::AudioLines, None, self.view == View::Meetings, None),
            ("nav_scheduled", "Scheduled", IconName::Clock, None, self.view == View::Scheduled, None),
            ("nav_crew", "Crew", IconName::Bot, None, self.view == View::Crew, None),
        ];
        if crate::ui::views::MAIL_VISIBLE {
            nav_items.insert(4, ("nav_mail", "Mail", IconName::Mail, None, self.view == View::Mail, None));
        }
        if crate::ui::views::finance_visible(self) {
            nav_items.push(("nav_finance", "Finance", IconName::ChartLine, None, self.view == View::Finance, None));
        }
        let nav_active = nav_items.iter().position(|r| r.4);
        let nav_hl = nav_glide.highlight(
            |i| i as f32 * (ROW_H + NAV_GAP),
            nav_active,
            |_| ROW_H,
            &p,
            window,
            cx,
        );
        let mut nav_list = div().relative().flex().flex_col().gap(px(NAV_GAP)).child(nav_hl);
        for (idx, (id, label, icon, shortcut, active, badge)) in nav_items.into_iter().enumerate() {
            let click: NavClick = match id {
                "nav_new_chat" => NavClick::NewChat,
                "nav_home" => NavClick::View(View::Today),
                "nav_motes" => NavClick::View(View::Motes),
                "nav_inbox" => NavClick::View(View::Inbox),
                "nav_notes" => NavClick::View(View::Notes),
                "nav_meetings" => NavClick::View(View::Meetings),
                "nav_mail" => NavClick::View(View::Mail),
                "nav_finance" => NavClick::View(View::Finance),
                "nav_crew" => NavClick::View(View::Crew),
                _ => NavClick::View(View::Scheduled),
            };
            nav_list = nav_list.child(self.nav_row(
                id, label, icon, shortcut, active, badge, &nav_glide, idx, click, &p, window, cx,
            ));
        }
        let nav = div()
            .flex()
            .flex_none()
            .flex_col()
            .px(px(8.))
            .pt(px(16.))
            .pb(px(8.))
            .child(nav_list)
            .children(self.sidebar_open.then(|| self.meetings_indicator(false, window, cx)).flatten().map(|i| div().pt(px(6.)).child(i)));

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
        let on_projects = self.view == View::Projects;
        let add = {
            let feel = Feel::new(motion::key("sidebar.projects", "new"), window, cx);
            let fx = feel.sample(window, cx);
            div()
                .id("sidebar_new_project")
                .role(Role::Button)
                .aria_label("New project")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(6.))
                .bg(fx.mix(motion::clear(p.overlay_hover), p.overlay_hover))
                .opacity(fx.press_opacity())
                .cursor_pointer()
                .occlude()
                .on_hover(feel.on_hover())
                .on_mouse_down(MouseButton::Left, feel.on_down())
                .on_mouse_up(MouseButton::Left, feel.on_up())
                .on_mouse_up_out(MouseButton::Left, feel.on_up())
                .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("New project").build(window, cx))
                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                    this.open_view(View::Projects, window, cx);
                    this.open_new_project(window, cx);
                }))
                .child(widgets::icon(IconName::Plus, motion::mix_rgb(p.ink_muted, p.ink, fx.hover), 14.))
                .into_any_element()
        };
        let glide = Glide::new("sidebar.projects.glide", window, cx);
        let shown = &projects[..projects.len().min(HOME_PROJECTS)];
        let active_row = on_projects.then(|| match &self.active_project {
            None => Some(shown.len()),
            Some(id) => shown.iter().position(|(pid, _)| pid == id),
        });
        let hl = glide.highlight(|i| i as f32 * ROW_H, active_row.flatten(), |_| ROW_H, &p, window, cx);
        let mut list = div().relative().flex().flex_col().mt(px(2.)).child(hl);
        for (i, (pid, name)) in shown.iter().enumerate() {
            let open = pid.clone();
            list = list.child(self.project_row(
                format!("sidebar_proj_{pid}"),
                IconName::Folder,
                name.clone(),
                on_projects && self.active_project.as_deref() == Some(pid),
                Some(widgets::icon(IconName::ChevronRight, p.ink_faint, 14.)),
                (&glide, i),
                &p,
                window,
                cx,
                move |this, window, cx| this.open_project(&open, window, cx),
            ));
        }
        list = list.child(self.project_row(
            "sidebar_all_projects",
            IconName::FolderOpen,
            if projects.is_empty() { "Start a project" } else { "All projects" },
            on_projects && self.active_project.is_none(),
            None,
            (&glide, shown.len()),
            &p,
            window,
            cx,
            |this, window, cx| this.open_view(View::Projects, window, cx),
        ));
        let projects_section = div().flex().flex_col().flex_none().px(px(8.)).pt(px(8.)).child(section_label_row("Projects", Some(add), &p)).child(list);

        // Chats: Today (same local day) / This week (rolling 7A-24h) / Earlier,
        // newest first, each rendered only when non-empty.
        let (today, week, earlier) = bucket_chats(&self.chat_summaries);
        let mut chats_section = div().flex().flex_col().px(px(8.)).pt(px(8.)).pb(px(12.));
        let mut first_bucket = true;
        for (key, label, items) in [("today", "Today", today), ("week", "This week", week), ("earlier", "Earlier", earlier)] {
            if items.is_empty() {
                continue;
            }
            let glide = Glide::new(format!("sidebar.chats.{key}.glide"), window, cx);
            let active_idx = items.iter().position(|c| chat_is_active(self, c));
            let tops: Vec<f32> = items.iter().scan(0., |y, c| { let top = *y; *y += chat_row_h(c); Some(top) }).collect();
            let hl = glide.highlight(
                |i| tops.get(i).copied().unwrap_or(0.),
                active_idx,
                |i| items.get(i).map_or(CHAT_H, chat_row_h),
                &p,
                window,
                cx,
            );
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
            .restrict_scroll_to_axis()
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
            .child(self.pane_track(div().flex().flex_col().size_full().child(nav).child(scroll), &all_projects, window, cx))
            .child(footer)
            .into_any_element()
    }

    /// Home and the open project side by side on one track. Opening a project (or
    /// its tag on a chat) slides into it; "All chats" or Ctrl+[ slides back.
    fn pane_track(&self, home: Div, projects: &[Value], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(id) = &self.sidebar_project {
            SHOWN_PROJECT.with(|s| *s.borrow_mut() = Some(id.clone()));
        }
        let shown = SHOWN_PROJECT.with(|s| s.borrow().clone()).and_then(|id| projects.iter().find(|p| p.get("id").and_then(Value::as_str) == Some(id.as_str())).cloned());
        let into = self.sidebar_project.is_some() && shown.is_some();
        // A spring of about 350ms with no bounce, as the React sidebar's.
        let slide: f32 = window.with_id("sidebar.panes", |window| {
            motion::tween_value("slide", if into { 1.0_f32 } else { 0.0 }, motion::smooth(Duration::from_millis(350)), window, cx)
        });
        let pane = |d: Div| d.flex().flex_col().flex_none().w(px(PANE_W)).h_full().min_h(px(0.));
        let mut track = div().absolute().top_0().bottom_0().left(px(-slide * PANE_W)).w(px(2. * PANE_W)).flex().child(pane(div()).child(home));
        if let Some(proj) = shown.filter(|_| slide > 0.001) {
            track = track.child(pane(div()).child(self.project_pane(&proj, window, cx)));
        }
        div()
            .id("sidebar_panes")
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| this.sidebar_swipe(ev, window, cx)))
            .child(track)
            .into_any_element()
    }

    /// The project's own sidebar: back to all chats, its name and folder, new chat,
    /// instructions and folder, then its chats and a few from elsewhere.
    fn project_pane(&self, proj: &Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = proj.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = proj.get("name").and_then(Value::as_str).unwrap_or("Project").to_string();
        let folder = proj.get("folder").and_then(Value::as_str).unwrap_or_default().to_string();
        let missing = proj.get("folder_missing").and_then(Value::as_bool).unwrap_or(false);
        let on_page = self.view == View::Projects && self.active_project.as_deref() == Some(id.as_str());

        let back_glide = Glide::new("sidebar.project.back.glide", window, cx);
        let back_hl = back_glide.highlight(|_| 0., None, |_| ROW_H, &p, window, cx);
        let back = div().relative().flex().flex_col().px(px(8.)).pt(px(16.)).pb(px(8.)).child(back_hl).child(self.nav_row(
            "nav_all_chats",
            "All chats",
            IconName::ChevronLeft,
            Some(shortcuts::hint(shortcuts::ALL_CHATS)),
            false,
            None,
            &back_glide,
            0,
            NavClick::AllChats,
            &p,
            window,
            cx,
        ));

        let friendly = crate::ui::page::friendly_path(&folder);
        let title = div()
            .px(px(16.))
            .pt(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(widgets::icon(IconName::FolderOpen, p.ink_muted, 16.))
                    .child(div().min_w(px(0.)).truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(name.clone())),
            )
            .when(!folder.is_empty(), |d| {
                let path = std::path::PathBuf::from(&folder);
                d.child(
                    div()
                        .id("sidebar_project_folder")
                        .mt(px(2.))
                        .pl(px(24.))
                        .truncate()
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .text_color(if missing { p.error_text() } else { p.ink_faint })
                        .cursor_pointer()
                        .hover(move |st| st.text_color(p.ink))
                        .occlude()
                        .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| this.sidebar_swipe(ev, window, cx)))
                        .on_click(move |_, _, _| {
                            let _ = crate::open::open_path(&path);
                        })
                        .child(if missing { "Folder can't be found".to_string() } else { friendly }),
                )
            });

        let glide = Glide::new("sidebar.project.glide", window, cx);
        let mut buttons: Vec<AnyElement> = Vec::new();
        let open = id.clone();
        buttons.push(self.project_row("sidebar_project_new", IconName::SquarePen, "New chat here", on_page, None, (&glide, 0), &p, window, cx, move |this, window, cx| {
            this.open_project(&open, window, cx)
        }));
        let (open, edit) = (id.clone(), proj.clone());
        buttons.push(self.project_row("sidebar_project_instructions", IconName::FileText, "Instructions", false, None, (&glide, 1), &p, window, cx, move |this, window, cx| {
            this.open_project(&open, window, cx);
            this.open_edit_project(&edit, window, cx);
        }));
        if !folder.is_empty() && !missing {
            let path = std::path::PathBuf::from(&folder);
            let count = crate::ui::views::project_extras::file_count(&id).map(|n| div().text_size(px(11.)).text_color(p.ink_faint).child(n.to_string()).into_any_element());
            buttons.push(self.project_row("sidebar_project_folder_open", IconName::Folder, "Open folder", false, count, (&glide, 2), &p, window, cx, move |_, _, _| {
                let _ = crate::open::open_path(&path);
            }));
        }
        let hl = glide.highlight(|i| i as f32 * ROW_H, on_page.then_some(0), |_| ROW_H, &p, window, cx);
        let actions = div().relative().flex().flex_col().px(px(8.)).pt(px(12.)).pb(px(8.)).child(hl).children(buttons);

        let mut own: Vec<ChatSummaryUi> = self.chat_summaries.iter().filter(|c| c.project_id == id).cloned().collect();
        own.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        let mut elsewhere: Vec<ChatSummaryUi> = self.chat_summaries.iter().filter(|c| c.project_id != id).cloned().collect();
        elsewhere.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        elsewhere.truncate(3);
        let names: HashMap<String, String> = self
            .projects
            .get("projects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|q| Some((q.get("id")?.as_str()?.to_string(), q.get("name").and_then(Value::as_str).unwrap_or("Project").to_string())))
            .collect();
        let mut lists = div().flex().flex_col().px(px(8.)).pb(px(12.));
        for (key, label, items) in [("own", "Chats", own), ("elsewhere", "Recent elsewhere", elsewhere)] {
            if items.is_empty() && key == "elsewhere" {
                continue;
            }
            let glide = Glide::new(format!("sidebar.project.{key}.glide"), window, cx);
            let active_idx = items.iter().position(|c| chat_is_active(self, c));
            let tops: Vec<f32> = items.iter().scan(0., |y, c| { let top = *y; *y += chat_row_h(c); Some(top) }).collect();
            let hl = glide.highlight(|i| tops.get(i).copied().unwrap_or(0.), active_idx, |i| items.get(i).map_or(CHAT_H, chat_row_h), &p, window, cx);
            let mut list = div().relative().flex().flex_col().mt(px(4.)).child(hl);
            // Only chats from elsewhere carry their project's tag.
            let tags = if key == "own" { HashMap::new() } else { names.clone() };
            for (idx, c) in items.iter().enumerate() {
                list = list.child(self.chat_row(c, Some((&glide, idx)), &tags, &p, window, cx));
            }
            if items.is_empty() {
                list = list.child(div().mt(px(4.)).px(px(8.)).text_size(px(12.)).text_color(p.ink_faint).child("No chats in this project yet."));
            }
            lists = lists.child(div().flex().flex_col().mt(px(if key == "own" { 4. } else { 16. })).child(section_label_row(label, None, &p)).child(list));
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(back)
            .child(title)
            .child(actions)
            .child(div().id("sidebar_project_scroll").flex_1().min_h(px(0.)).overflow_y_scroll().restrict_scroll_to_axis().track_scroll(&self.sidebar_project_scroll).mt(px(4.)).child(lists))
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
        let leave = Glide::new("sidebar.account.glide", window, cx).leave();
        let mut menu = div()
            .id("shell_account_menu")
            .on_hover(leave)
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
            // One highlight slides between the rows (React's GlideGroup): five rows, a divider, Sign out.
            .child(Glide::new("sidebar.account.glide", window, cx).highlight(|i| 4. + i as f32 * 34. + if i == 5 { 9. } else { 0. }, None, |_| 34., p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.)))
            .child(self.menu_item(
                "acct_settings",
                IconName::Settings,
                p.ink_muted,
                "Settings",
                Some(shortcuts::hint(shortcuts::SETTINGS)),
                0,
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
                1,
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
                1,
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
                2,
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
                3,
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
                4,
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
            5,
            p,
            window,
            cx,
            AccountAction::SignOut,
        ));
        // React's `animate-fade-in`: 180ms, rising 2px into place.
        menu.with_animation(
            "sidebar.account.menu_in",
            Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth),
            |el, d| el.opacity(d).bottom(px(44.0 - 2.0 * (1.0 - d))),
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
        at: usize,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Root>,
        action: AccountAction,
    ) -> AnyElement {
        let feel = Feel::new(motion::key("sidebar.menu", id), window, cx);
        let fx = feel.sample(window, cx);
        // The menu's sliding highlight shows the hover; a row draws no colour of its own.
        let bg = motion::clear(p.overlay_hover);
        let slide = Glide::new("sidebar.account.glide", window, cx).enter(at);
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
            .on_hover(feel.on_hover_with(slide))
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
            crate::ui::motes::mote_face_glyph(&look, 18.0, paused)
        } else {
            widgets::icon(icon_name, icon_fg, 16.)
        };
        div()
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
            .cursor_pointer()
            .occlude()
            // Occluded, so the sidebar's own swipe listener can't see scrolls here.
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| this.sidebar_swipe(ev, window, cx)))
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
                NavClick::AllChats => {
                    this.sidebar_project = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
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
                        .child(sc),
                )
            })
            .into_any_element()
    }

    /// A row in the project list: 12.5px, 16px icon, optional chevron.
    #[allow(clippy::too_many_arguments)]
    fn project_row(
        &self,
        id: impl Into<SharedString>,
        icon_name: IconName,
        label: impl Into<SharedString>,
        active: bool,
        trailing: Option<AnyElement>,
        (glide, idx): (&Glide, usize),
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    ) -> AnyElement {
        let id: SharedString = id.into();
        let label: SharedString = label.into();
        let feel = Feel::new(motion::key("sidebar.proj", id.clone()), window, cx);
        let fx = feel.sample(window, cx);
        let glide_listener = glide.listener(idx);
        let on_hover = feel.on_hover_with(move |h, w, cx| glide_listener(h, w, cx));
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
            row = row.child(t);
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
                        *v = Some(ChatMenuState { chat_id, anchor, picking: false });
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
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
                    // As in the React sidebar: the tag slides the sidebar into its project.
                    this.sidebar_project = Some(tag_project.clone());
                    // The pane counts the folder's files; load them unless a project page owns that state.
                    let page_open = this.view == View::Projects && this.active_project.is_some();
                    if !page_open && crate::ui::views::project_extras::file_count(&tag_project).is_none() {
                        this.load_project_extras(tag_project.clone(), cx);
                    }
                    cx.notify();
                }))
                .child(proj_name.clone())
                .into_any_element()
        });

        let height = chat_row_h(c);
        let more_btn = self.chat_more_btn(&c.id, &feel, fx.hovered, (height - 28.) / 2., p, window, cx);

        div()
            .id(row_id)
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(px(height))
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
                    .children(self.chat_row_faces(c))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().truncate().child(title))
                            .children(self.last_words(c, p)),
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

fn is_group_row(c: &ChatSummaryUi) -> bool {
    // Shared chats without crew have a last speaker too.
    !c.crew_ids.is_empty() || c.last_speaker.is_some()
}

fn chat_row_h(c: &ChatSummaryUi) -> f32 {
    if is_group_row(c) && !c.last_preview.trim().is_empty() { GROUP_H } else { CHAT_H }
}

/// The start of a message without its formatting marks, on one line.
fn plain_words(text: &str) -> String {
    let text = text.replace(['*', '`', '_', '#', '>'], "");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Root {
    /// Who a chat is with: a member's face, or up to three overlapping ones for a group.
    fn chat_row_faces(&self, c: &ChatSummaryUi) -> Option<AnyElement> {
        let member = |id: &str| self.crew_members.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(id));
        let face = |m: &Value, size: f32| {
            let field = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            crate::ui::crew_face::crew_face(&field("avatar"), &field("color"), size)
        };
        if c.crew_ids.is_empty() {
            return member(&c.crew_id).map(|m| face(m, 18.).into_any_element());
        }
        let shown: Vec<&Value> = c.crew_ids.iter().filter_map(|id| member(id)).take(3).collect();
        (!shown.is_empty()).then(|| {
            div()
                .flex()
                .flex_none()
                .children(shown.into_iter().enumerate().map(|(i, m)| face(m, 20.).when(i > 0, |d| d.ml(px(-8.)))))
                .into_any_element()
        })
    }

    /// "Max: the latest words" under a group chat's title.
    fn last_words(&self, c: &ChatSummaryUi, p: &Palette) -> Option<AnyElement> {
        if chat_row_h(c) != GROUP_H {
            return None;
        }
        let last = c.last_speaker.as_deref()?;
        let member = self.crew_members.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(last));
        let name = match (last.strip_prefix(crate::ui::views::crew_extras::ROOM_PREFIX), member) {
            _ if last.is_empty() => "You".to_string(),
            (Some(person), _) => person.to_string(),
            (None, m) => m.and_then(|m| m.get("name")).and_then(Value::as_str).unwrap_or_default().to_string(),
        };
        let color = member.and_then(|m| m.get("color")).and_then(Value::as_str).and_then(crate::appearance::parse_hex);
        let ink = color.map_or(p.ink_muted, |c| crate::appearance::readable(p.paper_sidebar.blend(p.overlay_selected), c, 4.5));
        let who = name.split_whitespace().next().map(|n| format!("{n}: ")).unwrap_or_default();
        let text = format!("{who}{}", plain_words(&c.last_preview));
        let mark = HighlightStyle { color: Some(ink.into()), font_weight: Some(FontWeight::MEDIUM), ..Default::default() };
        Some(
            div()
                .truncate()
                .text_size(px(11.5))
                .line_height(px(17.))
                .font_weight(FontWeight::NORMAL)
                .text_color(p.ink_muted)
                .child(StyledText::new(text).with_highlights([(0..who.len(), mark)]))
                .into_any_element(),
        )
    }
}

enum NavClick {
    NewChat,
    View(View),
    AllChats,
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
        // 4 or 5 rows of 34, two rules (9 each) and the panel's edge (10).
        assert_eq!((chat_menu_h(false), chat_menu_h(true)), (164.0, 198.0));
        // The line that says there are no projects takes one row; a long list stops at 220.
        assert_eq!((project_picker_h(0), project_picker_h(2), project_picker_h(50)), (72.0, 106.0, 230.0));
    }
}

#[cfg(test)]
mod swipe_tests {
    use super::*;
    use core::prelude::v1::test;
    use std::time::{Duration, Instant};

    #[test]
    fn a_sideways_swipe_switches_once_and_a_scroll_does_not() {
        let t = Instant::now();
        let mut s = Swipe::default();
        assert_eq!(s.feed(-20.0, 2.0, t, true), None);
        assert_eq!(s.feed(-30.0, 2.0, t, false), Some(true));
        // The rest of the same gesture, and its momentum, switch nothing more.
        assert_eq!(s.feed(-80.0, 0.0, t + Duration::from_millis(100), false), None);
        // A new gesture to the right goes home.
        assert_eq!(s.feed(60.0, 0.0, t + Duration::from_millis(400), false), Some(false));
        // A mostly vertical scroll never switches.
        let mut v = Swipe::default();
        assert_eq!(v.feed(-45.0, 90.0, t, true), None);
    }
}
