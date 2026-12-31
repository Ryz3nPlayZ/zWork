//! The parts every page is built from: page frame, lists, buttons, fields,
//! menus, dialogs and the states in between. Values follow design.md.
//!
//! Everything clickable here goes through [`clickable`], so it can be reached
//! with Tab, shows a focus ring and answers to Enter and Space.
// Pages move over one by one; until the last one has, some parts have no user yet.
#![allow(dead_code)]

use crate::clock::clock;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::base::{A11yDisabledExt, FocusTrapElement, Scrollbar, ScrollbarAxis};
use gpui_kit::component::input::{self, Input, InputState, Textarea, TextareaState};
use gpui_kit::component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Root;
use crate::theme::Palette;
use crate::ui::motion::{self, Feel};
use crate::ui::widgets;

pub(crate) const PAGE_W: f32 = 960.;
pub(crate) const SETTINGS_W: f32 = 720.;
pub(super) const SIDE_PAD: f32 = 24.;
/// Below this much content width, columns stack and the search gets its own row.
const NARROW: f32 = 640.;
const MENU_W: f32 = 208.;
const MENU_ROW: f32 = 32.;
pub(crate) const SCRIM: f32 = 0.42;

pub(crate) type Act = Rc<dyn Fn(&mut Root, &mut Window, &mut Context<Root>)>;

pub(crate) fn act(f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static) -> Act {
    Rc::new(f)
}

// ---------------------------------------------------------------------------
// Keyboard
// ---------------------------------------------------------------------------

/// Two rings without blur: a gap in the surface color, then 2px of ink.
pub(crate) fn focus_ring(p: &Palette) -> Vec<BoxShadow> {
    let ring = |color: Rgba, spread: f32| BoxShadow::new(px(0.), px(0.), color.into()).spread_radius(px(spread));
    vec![ring(p.ink, 4.), ring(p.paper, 2.)]
}

/// The ring for something inside a list, where an outer one would be cut off.
pub(crate) fn focus_ring_inside(p: &Palette) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), p.ink.into()).spread_radius(px(2.)).inset()]
}

/// A box that works like a button with the mouse and the keyboard. Finish it with [`done`].
pub(crate) fn clickable(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: &Palette,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> Stateful<Div> {
    let ring = focus_ring(p);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.into())
        .tab_index(0)
        .cursor_pointer()
        .focus_visible(move |s| s.shadow(ring))
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            // A button inside a clickable row must not also open the row.
            cx.stop_propagation();
            f(this, window, cx)
        }))
}

/// Ends a [`clickable`]: Tab scrolls it into view.
pub(crate) fn done(el: Stateful<Div>) -> AnyElement {
    el.a11y_disabled(false).into_any_element()
}

fn feel_on(el: Stateful<Div>, feel: &Feel) -> Stateful<Div> {
    el.on_hover(feel.on_hover())
        .on_mouse_down(MouseButton::Left, feel.on_down())
        .on_mouse_up(MouseButton::Left, feel.on_up())
        .on_mouse_up_out(MouseButton::Left, feel.on_up())
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Primary,
    Secondary,
    Quiet,
    /// Only for the last step in [`confirm`].
    Danger,
    /// A destructive entry point that asks first (Delete project…): quiet, in the error colour.
    QuietDanger,
}

pub(crate) struct Btn {
    id: SharedString,
    label: SharedString,
    kind: Kind,
    icon: Option<IconName>,
    small: bool,
    disabled: bool,
    pressed: Option<bool>,
    focus: Option<FocusHandle>,
}

pub(crate) fn button(id: impl Into<SharedString>, label: impl Into<SharedString>, kind: Kind) -> Btn {
    Btn { id: id.into(), label: label.into(), kind, icon: None, small: false, disabled: false, pressed: None, focus: None }
}

impl Btn {
    pub(crate) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    pub(crate) fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// For a button that stays on or off, such as a day of the week.
    pub(crate) fn pressed(mut self, on: bool) -> Self {
        self.pressed = Some(on);
        self
    }
    /// Gives it the handle a [`Root::dialog`] focuses first.
    pub(crate) fn focus(mut self, handle: FocusHandle) -> Self {
        self.focus = Some(handle);
        self
    }

    pub(crate) fn on(
        self,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Root>,
        f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    ) -> AnyElement {
        let feel = Feel::new(motion::key("page.button", self.id.clone()), window, cx);
        let fx = feel.sample(window, cx);
        let clear = motion::clear(p.overlay_hover);
        let (bg, hover, fg, border) = match self.kind {
            Kind::Primary => (p.ink, p.ink_soft, p.paper, p.ink),
            Kind::Secondary => (p.paper, p.paper.blend(p.overlay_hover), p.ink, p.line_strong),
            Kind::Quiet => (clear, p.overlay_hover, p.ink_soft, clear),
            Kind::QuietDanger => (clear, p.overlay_hover, p.error_text(), clear),
            Kind::Danger => (p.error_text(), motion::mix_rgb(p.error_text(), p.ink, 0.15), p.paper, p.error_text()),
        };
        let look = |d: Stateful<Div>| {
            d.flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .h(px(if self.small { 28. } else { 32. }))
                .px(px(if self.small { 10. } else { 12. }))
                .rounded(px(if self.small { 7. } else { 8. }))
                .border_1()
                .border_color(border)
                .bg(if self.disabled { bg.into() } else { fx.mix(bg, hover) })
                .text_size(px(if self.small { 12. } else { 12.5 }))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .whitespace_nowrap()
                .children(self.icon.map(|i| widgets::icon(i, fg, 14.)))
                .child(self.label.clone())
        };
        if self.disabled {
            let el = div().id(self.id.clone()).role(Role::Button).aria_label(self.label.clone());
            return look(el).opacity(0.4).cursor_not_allowed().a11y_disabled(true).into_any_element();
        }
        let mut el = feel_on(clickable(self.id.clone(), self.label.clone(), p, cx, f), &feel);
        if let Some(on) = self.pressed {
            el = el.aria_toggled(if on { Toggled::True } else { Toggled::False });
        }
        if let Some(handle) = &self.focus {
            el = el.track_focus(&handle.clone().tab_stop(true));
        }
        done(look(el).opacity(fx.press_opacity()))
    }
}

/// A 32px icon with a tooltip that also names it for screen readers.
pub(crate) fn icon_button(
    id: impl Into<SharedString>,
    icon: IconName,
    label: impl Into<SharedString>,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    done(icon_box(id.into(), icon, label.into(), p, window, cx, f))
}

/// A row's own small button (React's `RowIconButton` in `actions`): hidden until the pointer is on
/// the row named by `row` (its `.group`) or the button has keyboard focus, so Tab never lands on
/// something nobody can see, and typing elsewhere doesn't show every row's buttons.
pub(crate) fn row_icon(
    id: impl Into<SharedString>,
    icon: IconName,
    label: impl Into<SharedString>,
    row: impl Into<SharedString>,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    let ring = focus_ring(p);
    let shown = row_reveal(row, window, cx);
    done(
        icon_box(id.into(), icon, label.into(), p, window, cx, f)
            .size(px(28.))
            .rounded(px(7.))
            .opacity(shown)
            .focus_visible(move |s| s.shadow(ring).opacity(1.)),
    )
}

/// Hover state of the row named `row`. The row puts `.on_hover(row_feel(..).on_hover())` on itself
/// (GPUI's `group_hover` can't animate), so what it reveals can fade.
pub(crate) fn row_feel(row: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Feel {
    Feel::new(motion::key("page.row", row.into()), window, cx)
}

/// 0→1 as the pointer comes onto the row named `row`: React's `opacity-0 group-hover:opacity-100
/// transition-opacity duration-150`.
pub(crate) fn row_reveal(row: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> f32 {
    let feel = row_feel(row, window, cx);
    let on = feel.sample(window, cx).hovered;
    feel.tween("reveal", if on { 1. } else { 0. }, Duration::from_millis(150), window, cx)
}

/// An icon button with a border, for a toolbar beside text buttons (the week's arrows, Home's refresh).
pub(crate) fn outline_icon_button(
    id: impl Into<SharedString>,
    icon: IconName,
    label: impl Into<SharedString>,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    done(icon_box(id.into(), icon, label.into(), p, window, cx, f).border_1().border_color(p.line))
}

thread_local! {
    /// Whether a "…" menu is on screen, for tooltips, which can't read `Root`.
    static MENU_IS_OPEN: Cell<bool> = const { Cell::new(false) };
}

fn icon_box(
    id: SharedString,
    icon: IconName,
    label: SharedString,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> Stateful<Div> {
    let feel = Feel::new(motion::key("page.icon", id.clone()), window, cx);
    let fx = feel.sample(window, cx);
    feel_on(clickable(id, label.clone(), p, cx, f), &feel)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(px(8.))
        .bg(fx.mix(motion::clear(p.overlay_hover), p.overlay_hover))
        .opacity(fx.press_opacity())
        .tooltip(move |window, cx| {
            // The hint must not cover the menu this button has just opened.
            if MENU_IS_OPEN.get() {
                return cx.new(|_| gpui_kit::gpui::Empty).into();
            }
            gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx)
        })
        .child(widgets::icon(icon, motion::mix_rgb(p.ink_muted, p.ink, fx.hover), 16.))
}

// ---------------------------------------------------------------------------
// Page frame
// ---------------------------------------------------------------------------

/// Title row (with an optional way back, search and actions), subtitle, content.
pub(crate) struct Page {
    id: &'static str,
    title: SharedString,
    subtitle: SharedString,
    back: Option<(SharedString, Act)>,
    search: Option<AnyElement>,
    actions: Vec<AnyElement>,
    width: f32,
}

pub(crate) fn page_shell(id: &'static str, title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> Page {
    Page { id, title: title.into(), subtitle: subtitle.into(), back: None, search: None, actions: Vec::new(), width: PAGE_W }
}

impl Page {
    pub(crate) fn back(mut self, label: impl Into<SharedString>, f: Act) -> Self {
        self.back = Some((label.into(), f));
        self
    }
    pub(crate) fn search(mut self, field: Option<AnyElement>) -> Self {
        self.search = field;
        self
    }
    pub(crate) fn action(mut self, el: AnyElement) -> Self {
        self.actions.push(el);
        self
    }
    pub(crate) fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub(crate) fn body(self, root: &Root, content: impl IntoElement, window: &mut Window, cx: &mut Context<Root>) -> AnyElement {
        let p = root.palette;
        let title = self.title.clone();
        // React's PageShell: the title and subtitle on the left, the actions on the right lined
        // up with the subtitle's foot, and the toolbar (search) on its own row under them.
        let name = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .h(px(32.))
            .when_some(self.back, |d, (label, go)| {
                let id = format!("{}_back", self.id);
                let go = move |this: &mut Root, w: &mut Window, cx: &mut Context<Root>| go(this, w, cx);
                // Without a title the button says where it goes.
                let back = if title.is_empty() {
                    button(id, label, Kind::Quiet).icon(IconName::ArrowLeft).on(&p, window, cx, go)
                } else {
                    icon_button(id, IconName::ArrowLeft, label, &p, window, cx, go)
                };
                d.child(div().flex_none().ml(px(-8.)).child(back))
            })
            .child(
                div()
                    .id(SharedString::from(format!("{}_title", self.id)))
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(22.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .child(title),
            );
        // Sized to its words, like CSS flex-wrap: a subtitle too long to share the row with the
        // actions pushes them onto a row of their own under it (Crew, Meetings in React).
        let words = div().flex().flex_col().min_w(px(0.)).max_w_full().child(name).when(!self.subtitle.is_empty(), |d| {
            d.child(
                div()
                    .mt(px(2.))
                    .w_full()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(p.ink_muted)
                    .child(self.subtitle.clone()),
            )
        });
        let head = div()
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(px(12.))
            .w_full()
            .child(words)
            .when(!self.actions.is_empty(), |d| d.child(div().flex().flex_none().items_center().gap(px(6.)).children(self.actions)));
        let col = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(self.width + 2. * SIDE_PAD))
            // At least the window's height, so a page-level empty state can fill what's left
            // (React's `min-h-full` column with `flex-1` content).
            .min_h_full()
            .px(px(SIDE_PAD))
            .pt(px(30.))
            .pb(px(64.))
            .child(head)
            .when_some(self.search, |d, s| d.child(div().mt(px(20.)).mb(px(-4.)).child(s)))
            .child(div().flex().flex_col().flex_1().w_full().mt(px(20.)).child(content));
        let scroll = window.use_keyed_state(self.id, cx, |_, _| ScrollHandle::new()).read(cx).clone();
        // Tab brings the title row back to the very edge, which would cut its focus ring.
        if (-4. ..0.).contains(&scroll.offset().y.as_f32()) {
            scroll.set_offset(point(px(0.), px(0.)));
        }
        let area = div()
            .id(self.id)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(div().w_full().min_h_full().flex().justify_center().child(motion::fade_in(col, SharedString::from(format!("{}_in", self.id)))));
        Scrollbar::bind_scroll_parent(area, Rc::new(scroll), ScrollbarAxis::Vertical).into_any_element()
    }
}

impl Root {
    /// Decided by the room the content has, not by the window.
    pub(crate) fn is_narrow(&self, window: &Window) -> bool {
        let sidebar = if self.sidebar_open || self.view == crate::app::View::Settings { super::SIDEBAR_W } else { 0. };
        window.viewport_size().width.as_f32() - sidebar - 10. - 2. * SIDE_PAD < NARROW
    }
}

/// A heading with an optional count and action, and what belongs under it. Leave 32 between sections.
pub(crate) fn section(p: &Palette, title: impl Into<SharedString>, count: Option<usize>, action: Option<AnyElement>, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .min_h(px(20.))
                .child(div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(title.into()))
                .children(count.map(|n| div().text_size(px(12.)).text_color(p.ink_muted).child(n.to_string())))
                .child(div().flex_1())
                .children(action),
        )
        .child(body)
}

// ---------------------------------------------------------------------------
// Lists and cards
// ---------------------------------------------------------------------------

pub(crate) struct Row {
    id: SharedString,
    title: SharedString,
    strong: bool,
    second: SharedString,
    leading: Option<AnyElement>,
    trailing: Vec<AnyElement>,
    open: Option<Act>,
    problem: Option<SharedString>,
    body: Option<Option<AnyElement>>,
    instead: Option<AnyElement>,
    muted: bool,
    hover: Vec<AnyElement>,
    body_inset: f32,
}

pub(crate) fn list_row(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Row {
    Row {
        id: id.into(),
        title: title.into(),
        strong: false,
        second: SharedString::default(),
        leading: None,
        trailing: Vec::new(),
        open: None,
        problem: None,
        body: None,
        instead: None,
        muted: false,
        hover: Vec::new(),
        body_inset: 0.,
    }
}

impl Row {
    /// Words in the error color before the second line.
    pub(crate) fn problem(mut self, text: impl Into<SharedString>) -> Self {
        self.problem = Some(text.into());
        self
    }
    /// For a row that opens in place: what shows under it, or None while it is closed.
    pub(crate) fn body(mut self, body: Option<AnyElement>) -> Self {
        self.body = Some(body);
        self
    }
    /// Shows this in the row's place, such as an [`undo_row`].
    pub(crate) fn instead(mut self, el: AnyElement) -> Self {
        self.instead = Some(el);
        self
    }
    /// Paused or off: the title in the muted ink, as React's `ListRow muted`.
    pub(crate) fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
    /// Before the trailing items: a [`row_icon`] named with this row's id (React's `actions`).
    pub(crate) fn hover_action(mut self, el: impl IntoElement) -> Self {
        self.hover.push(el.into_any_element());
        self
    }
    /// Lines the open row's body up under the title: the leading item's width plus the gap.
    pub(crate) fn body_inset(mut self, px_: f32) -> Self {
        self.body_inset = px_;
        self
    }
    pub(crate) fn second(mut self, text: impl Into<SharedString>) -> Self {
        self.second = text.into();
        self
    }
    /// Unread or open.
    pub(crate) fn strong(mut self, strong: bool) -> Self {
        self.strong = strong;
        self
    }
    pub(crate) fn leading(mut self, el: AnyElement) -> Self {
        self.leading = Some(el);
        self
    }
    pub(crate) fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing.push(el.into_any_element());
        self
    }
    pub(crate) fn open(mut self, f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static) -> Self {
        self.open = Some(act(f));
        self
    }
}

/// One card of rows. The line between two rows goes away next to the row under the pointer.
pub(crate) fn list_group(rows: Vec<Row>, p: &Palette, window: &mut Window, cx: &mut Context<Root>) -> AnyElement {
    let feels: Vec<_> = rows
        .iter()
        .map(|r| {
            let feel = row_feel(r.id.clone(), window, cx);
            let fx = feel.sample(window, cx);
            (feel, fx)
        })
        .collect();
    let mut card = card_box(p).flex().flex_col().p(px(4.));
    for (i, row) in rows.into_iter().enumerate() {
        let (feel, fx) = &feels[i];
        if i > 0 {
            let near = row.open.is_some() && (fx.hovered || feels[i - 1].1.hovered);
            let line = if p.is_dark { p.line } else { p.line_soft };
            card = card.child(div().mx(px(12.)).h(px(1.)).flex_none().when(!near, |d| d.bg(line)));
        }
        if let Some(el) = row.instead {
            card = card.child(el);
            continue;
        }
        let open_now = row.body.as_ref().map(Option::is_some);
        let weight = if row.strong { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM };
        let look = |d: Stateful<Div>| {
            d.flex()
                .items_center()
                .gap(px(12.))
                .w_full()
                .min_h(px(52.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .children(row.leading)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .child(cut_title(row.title.clone(), if row.muted { FontWeight::NORMAL } else { weight }, if row.muted { p.ink_muted } else { p.ink }))
                        .when(!row.second.is_empty() || row.problem.is_some(), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .children(row.problem.map(|w| div().flex_none().text_color(p.error_text()).child(w)))
                                    .child(div().flex_1().min_w(px(0.)).truncate().text_color(p.ink_soft).child(row.second.clone())),
                            )
                        }),
                )
                // Make these with `row_icon`, which shows them on hover or keyboard focus; hidden,
                // they keep their room, so the title doesn't jump.
                .children(row.hover)
                .children(row.trailing)
        };
        card = card.child(match row.open {
            Some(open) => {
                let ring = focus_ring_inside(p);
                let el = clickable(row.id.clone(), row.title.clone(), p, cx, move |this, w, cx| open(this, w, cx))
                    .when_some(open_now, |d, open| d.aria_expanded(open));
                done(look(feel_on(el, feel)).bg(fx.mix(motion::clear(p.overlay_hover), p.overlay_hover)).focus_visible(move |s| s.shadow(ring)))
            }
            None => look(div().id(row.id.clone()).on_hover(feel.on_hover())).into_any_element(),
        });
        if let Some(body) = row.body.flatten() {
            card = card.child(motion::fade_in(div().w_full().px(px(12.)).pl(px(12. + row.body_inset)).pt(px(4.)).pb(px(12.)).child(body), SharedString::from(format!("{}_body", row.id))));
        }
    }
    card.into_any_element()
}

/// A title on one line. One long enough to be cut shows in full in a tooltip.
pub(crate) fn cut_title(title: impl Into<SharedString>, weight: FontWeight, ink: Rgba) -> AnyElement {
    let title = title.into();
    let line = div().id(title.clone()).w_full().truncate().text_size(px(13.)).line_height(px(20.)).font_weight(weight).text_color(ink);
    let long = title.chars().count() > 44;
    line.child(title.clone())
        .when(long, |d| d.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(window, cx)))
        .into_any_element()
}

/// Text on the page itself that opens something. `expanded` is for what opens in place.
pub(crate) fn open_line(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    expanded: Option<bool>,
    content: impl IntoElement,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    let id = id.into();
    let feel = Feel::new(motion::key("page.line", id.clone()), window, cx);
    let fx = feel.sample(window, cx);
    let icon = if expanded == Some(true) { IconName::ChevronDown } else { IconName::ChevronRight };
    let el = feel_on(clickable(id, label, p, cx, f), &feel)
        .when_some(expanded, |d, open| d.aria_expanded(open))
        .flex()
        .items_center()
        .gap(px(12.))
        // The hover area reaches past the text, so the text stays in line with the rest.
        .mx(px(-8.))
        .my(px(-4.))
        .px(px(8.))
        .py(px(4.))
        .rounded(px(8.))
        .bg(fx.mix(motion::clear(p.overlay_hover), p.overlay_hover))
        .opacity(fx.press_opacity())
        .child(content)
        .child(widgets::icon(icon, p.ink_muted, 14.));
    done(el)
}

/// "just now", "4 min ago", "an hour ago", "5 hours ago", "yesterday", "3 days ago", then the
/// date: the project page's `timeAgo` in React (`ProjectView.tsx`). Takes seconds or milliseconds.
pub(crate) fn time_ago(ts: i64) -> String {
    time_ago_at(ts, chrono::Utc::now().timestamp_millis())
}

fn time_ago_at(ts: i64, now: i64) -> String {
    let ms = if ts < 1_000_000_000_000 { ts * 1000 } else { ts };
    let mins = (now - ms).max(0) / 60_000;
    let hours = mins / 60;
    match (mins, hours, hours / 24) {
        (0, ..) => "just now".into(),
        (m, 0, _) => format!("{m} min ago"),
        (_, 1, _) => "an hour ago".into(),
        (_, h, 0) => format!("{h} hours ago"),
        (.., 1) => "yesterday".into(),
        (.., d) if d < 7 => format!("{d} days ago"),
        _ => chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local).format("%b %-d").to_string()).unwrap_or_default(),
    }
}

/// A folder under the home folder as "~/…", the way React's `friendlyPath` shows it.
pub(crate) fn friendly_path(folder: &str) -> String {
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    match folder.strip_prefix(home.as_str()) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with(['/', '\\'])) => format!("~{rest}"),
        _ => folder.to_string(),
    }
}

/// "just now", "4 min ago", "2 h ago", "yesterday", "3 days ago", then the date: React's shared
/// `timeAgo` (lib/openExternal.ts), which rounds. Takes seconds or milliseconds.
pub(crate) fn time_ago_short(ts: i64) -> String {
    time_ago_short_at(ts, chrono::Utc::now().timestamp_millis())
}

fn time_ago_short_at(ts: i64, now: i64) -> String {
    let ms = if ts < 1_000_000_000_000 { ts * 1000 } else { ts };
    let round = |a: i64, b: i64| (a + b / 2) / b;
    let s = round((now - ms).max(0), 1000);
    if s < 60 {
        return "just now".into();
    }
    let m = round(s, 60);
    if m < 60 {
        return format!("{m} min ago");
    }
    let h = round(m, 60);
    if h < 24 {
        return format!("{h} h ago");
    }
    match round(h, 24) {
        1 => "yesterday".into(),
        d if d < 7 => format!("{d} days ago"),
        _ => chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local).format("%b %-d").to_string()).unwrap_or_default(),
    }
}

/// "9:10 AM" today, else "Dec 20".
pub(crate) fn time_or_day(ms: i64) -> String {
    let now = chrono::Local::now().date_naive();
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local))
        .map(|d| if d.date_naive() == now { clock(d.time()) } else { d.format("%b %-d").to_string() })
        .unwrap_or_default()
}

/// Muted text at the end of a row, such as when it happened.
pub(crate) fn row_note(p: &Palette, text: impl Into<SharedString>) -> Div {
    div().flex_none().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_soft).child(text.into())
}

/// A fixed column at the start of a row: a time, and a smaller word under it.
pub(crate) fn time_col(p: &Palette, top: impl Into<SharedString>, bottom: impl Into<SharedString>, width: f32) -> AnyElement {
    let bottom = bottom.into();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .child(div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(top.into()))
        .when(!bottom.is_empty(), |d| d.child(div().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_soft).child(bottom)))
        .into_any_element()
}

fn card_box(p: &Palette) -> Div {
    div().w_full().rounded(px(16.)).border_1().border_color(p.line).bg(p.paper_raised)
}

/// Two columns of cards with the same height per row; one when `single`.
pub(crate) fn card_grid(cards: Vec<AnyElement>, single: bool) -> AnyElement {
    let cols = if single { 1 } else { 2 };
    div().grid().grid_cols(cols).gap(px(12.)).w_full().children(cards).into_any_element()
}

/// A card that opens something; all of it is the button.
pub(crate) fn open_card(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    content: impl IntoElement,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    let id = id.into();
    let feel = Feel::new(motion::key("page.card", id.clone()), window, cx);
    let fx = feel.sample(window, cx);
    done(
        feel_on(clickable(id, label, p, cx, f), &feel)
            .flex()
            .flex_col()
            .w_full()
            .min_h(px(132.))
            .rounded(px(16.))
            .border_1()
            .border_color(fx.mix(p.line, p.line_strong))
            .bg(p.paper_raised)
            .px(px(16.))
            .pt(px(12.))
            .pb(px(14.))
            .opacity(fx.press_opacity())
            .child(content),
    )
}

/// A field with its name above it, and a hint or what is wrong below.
pub(crate) fn labelled(p: &Palette, label: &'static str, field: impl IntoElement, hint: Option<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .w_full()
        .child(div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(label))
        .child(field)
        .children(hint)
}

pub(crate) fn hint(p: &Palette, text: impl Into<SharedString>) -> AnyElement {
    div().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_soft).child(text.into()).into_any_element()
}

/// A line that shows or hides what is under it (React's project `History`): its name, and a
/// chevron on the right that turns over as it opens.
pub(crate) fn fold(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    open: bool,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    let (id, title) = (id.into(), title.into());
    let feel = Feel::new(motion::key("page.fold", id.clone()), window, cx);
    let fx = feel.sample(window, cx);
    let fg = motion::mix_rgb(p.ink_muted, p.ink, fx.hover);
    let turn: f32 = window.with_id(motion::key("page.fold.turn", id.clone()), |window| {
        motion::tween_value("angle", if open { std::f32::consts::PI } else { 0. }, motion::smooth(Duration::from_millis(150)), window, cx)
    });
    done(
        feel_on(clickable(id, title.clone(), p, cx, f), &feel)
            .aria_expanded(open)
            .flex()
            .items_center()
            .justify_between()
            .py(px(4.))
            .px(px(4.))
            .mx(px(-4.))
            .rounded(px(6.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .child(title)
            .child(crate::ui::chat::chevron_svg(fg, 14., turn)),
    )
}

// ---------------------------------------------------------------------------
// Fields
// ---------------------------------------------------------------------------

fn field_box(focused: bool, p: &Palette) -> Div {
    div()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(if focused { p.ink } else { p.line_strong })
        .bg(p.paper_sunken)
        // With the border this makes a 2px edge, without moving the text.
        .when(focused, |d| d.shadow(vec![BoxShadow::new(px(0.), px(0.), p.ink.into()).spread_radius(px(1.))]))
}

pub(crate) fn text_field(state: &Entity<InputState>, p: &Palette, window: &Window, cx: &App) -> AnyElement {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    field_box(focused, p)
        .h(px(32.))
        .flex()
        .items_center()
        .child(Input::new(state).appearance(false).bordered(false).focus_bordered(false))
        .into_any_element()
}

/// The big field that starts a chat. Enter sends too; its owner listens for that.
pub(crate) fn ask_box(
    id: &'static str,
    state: &Entity<InputState>,
    label: &'static str,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    send: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    // Like the chat's box: the send button only looks ready when there's something to send.
    let filled = !state.read(cx).value().trim().is_empty();
    let feel = Feel::new(motion::key("page.send", id), window, cx);
    let fx = feel.sample(window, cx);
    let go = feel_on(clickable(format!("{id}_send"), "Send", p, cx, send), &feel)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(34.))
        .rounded(px(8.))
        .when(filled, |d| d.bg(fx.mix(p.ink, p.ink_soft)).opacity(fx.press_opacity()))
        .when(!filled, |d| d.bg(p.ink.opacity(0.07)).cursor_default())
        .child(widgets::icon(IconName::ArrowUp, if filled { p.paper } else { p.ink_faint }, 16.));
    // It has the focus when Home opens, so it says so quietly.
    field_box(false, p)
        .when(focused, |d| d.border_color(p.ink))
        .rounded(px(16.))
        .h(px(52.))
        .flex()
        .items_center()
        .pl(px(4.))
        .pr(px(8.))
        .child(div().flex_1().min_w(px(0.)).child(Input::new(state).appearance(false).bordered(false).focus_bordered(false).aria_label(label)))
        .child(done(go))
        .into_any_element()
}

pub(crate) fn text_area(state: &Entity<TextareaState>, height: f32, p: &Palette, window: &Window, cx: &App) -> AnyElement {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    field_box(focused, p)
        // Tab goes to the next field, as in every form, instead of indenting.
        .capture_action(|_: &input::IndentInline, window, cx| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .capture_action(|_: &input::OutdentInline, window, cx| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
        .child(Textarea::new(state).appearance(false).bordered(false).h(px(height)))
        .into_any_element()
}

/// Escape clears it first; see [`Root::clear_focused_search`].
pub(crate) fn search_field(
    id: &'static str,
    state: &Entity<InputState>,
    label: &'static str,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    let filled = !state.read(cx).value().is_empty();
    let clear = state.clone();
    let on_key = state.clone();
    field_box(focused, p)
        .id(id)
        .flex_none()
        .w(px(240.))
        .h(px(32.))
        .flex()
        .items_center()
        .pl(px(10.))
        .on_key_down(cx.listener(move |_this, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key == "escape" && !on_key.read(cx).value().is_empty() {
                on_key.update(cx, |s, cx| s.set_value("", window, cx));
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .child(widgets::icon(IconName::Search, p.ink_muted, 14.))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(Input::new(state).appearance(false).bordered(false).focus_bordered(false).cleanable(false).aria_label(label)),
        )
        .when(filled, |d| {
            d.child(icon_button(format!("{id}_clear"), IconName::X, "Clear search", p, window, cx, move |_this, window, cx| {
                clear.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    s.focus(window, cx);
                });
                cx.notify();
            }))
        })
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Nothing, not yet, went wrong, undo
// ---------------------------------------------------------------------------

/// Dashed box: what is missing, one sentence, and the button that fills it.
pub(crate) fn empty_state(p: &Palette, title: impl Into<SharedString>, sentence: impl Into<SharedString>, action: Option<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(px(2.))
        .px(px(24.))
        .py(px(32.))
        .rounded(px(16.))
        .border_1()
        .border_dashed()
        .border_color(p.line_strong)
        .child(div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(title.into()))
        .child(div().max_w(px(440.)).text_size(px(13.)).line_height(px(20.)).text_color(p.ink_soft).child(sentence.into()))
        .children(action.map(|a| div().mt(px(12.)).child(a)))
        .into_any_element()
}

/// A search that finds nothing.
pub(crate) fn no_match(id: &'static str, query: &str, state: &Entity<InputState>, p: &Palette, window: &mut Window, cx: &mut Context<Root>) -> AnyElement {
    let clear = state.clone();
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.))
        .w_full()
        .child(div().w_full().truncate().text_size(px(13.)).line_height(px(20.)).text_color(p.ink_soft).child(format!("Nothing matches “{query}”.")))
        .child(div().ml(px(-12.)).child(button(id, "Clear search", Kind::Quiet).on(p, window, cx, move |_this, window, cx| {
            clear.update(cx, |s, cx| s.set_value("", window, cx));
            cx.notify();
        })))
        .into_any_element()
}

/// Says what is loading, but only once it takes longer than a blink.
pub(crate) fn loading_row(id: &'static str, text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    let icon = svg_spinner(p.ink_muted);
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .h(px(52.))
        .text_size(px(13.))
        .text_color(p.ink_soft)
        .child(icon)
        .child(text.into())
        .with_animation(id, Animation::new(Duration::from_millis(400)), |d, t| d.opacity(((t - 0.5) * 2.).clamp(0., 1.)))
        .into_any_element()
}

pub(crate) fn svg_spinner(color: Rgba) -> AnyElement {
    gpui_kit::component::spinner::Spinner::new().icon(IconName::LoaderCircle).with_size(px(14.)).color(color.into()).into_any_element()
}

/// What failed, what is still safe, and a way to try again.
pub(crate) fn error_note(
    id: &'static str,
    text: impl Into<SharedString>,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    retry: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .w_full()
        .rounded(px(12.))
        .border_1()
        .border_color(p.line_strong)
        .bg(p.paper_raised)
        .pl(px(12.))
        .pr(px(8.))
        .py(px(8.))
        .child(widgets::icon(IconName::TriangleAlert, p.error_text(), 16.))
        .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).line_height(px(20.)).text_color(p.ink).child(text.into()))
        .child(button(id, "Try again", Kind::Secondary).small().on(p, window, cx, retry))
        .into_any_element()
}

/// Takes the place of a row for five seconds after something that is easy to take back.
pub(crate) fn undo_row(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    undo: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .min_h(px(52.))
        .px(px(12.))
        .text_size(px(13.))
        .text_color(p.ink_soft)
        .child(text.into())
        .child(button(id, "Undo", Kind::Quiet).small().on(p, window, cx, undo))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// The one menu
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct MenuItem {
    label: SharedString,
    icon: IconName,
    danger: bool,
    /// A line above this item, to start a new group.
    divider: bool,
    action: Act,
}

pub(crate) fn menu_item(label: impl Into<SharedString>, icon: IconName, f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static) -> MenuItem {
    MenuItem { label: label.into(), icon, danger: false, divider: false, action: act(f) }
}

impl MenuItem {
    pub(crate) fn divider_above(mut self, on: bool) -> Self {
        self.divider = on;
        self
    }
}

/// Deletes or disconnects: goes last, and asks first through [`Root::ask`].
pub(crate) fn danger_item(label: impl Into<SharedString>, icon: IconName, f: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static) -> MenuItem {
    MenuItem { danger: true, ..menu_item(label, icon, f) }
}

/// The menu that is open; there is never more than one.
pub(crate) struct Menu {
    anchor: Bounds<Pixels>,
    items: Vec<(MenuItem, FocusHandle)>,
    trap: FocusHandle,
    opener: Option<FocusHandle>,
}

/// The "…" button of a row. `label` names what the menu is for ("More for Trip ideas").
pub(crate) fn row_menu(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    items: Vec<MenuItem>,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let at = Rc::new(Cell::new(Bounds::default()));
    let seen = at.clone();
    let el = icon_box(id.into(), IconName::Ellipsis, label.into(), p, window, cx, move |this, window, cx| this.open_menu_at(at.get(), &items, window, cx));
    done(el.child(canvas(move |bounds, _, _| seen.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()))
}

/// A text button that opens a menu under it (Home's "Add to Home").
pub(crate) fn button_menu(btn: Btn, items: Vec<MenuItem>, p: &Palette, window: &mut Window, cx: &mut Context<Root>) -> AnyElement {
    let at = Rc::new(Cell::new(Bounds::default()));
    let seen = at.clone();
    let el = btn.on(p, window, cx, move |this, window, cx| this.open_menu_at(at.get(), &items, window, cx));
    div().relative().flex_none().child(el).child(canvas(move |bounds, _, _| seen.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()).into_any_element()
}

fn menu_height(items: usize, dividers: usize) -> f32 {
    items as f32 * MENU_ROW + dividers as f32 * 9. + 10.
}

/// Top-left corner and height of a menu: its right edge under the button's, above it
/// when there is more room there, and always inside the window.
fn menu_place(anchor: Bounds<Pixels>, height: f32, window: Size<Pixels>) -> (f32, f32, f32) {
    let (top, bottom) = (anchor.top().as_f32(), anchor.bottom().as_f32());
    let (w, h) = (window.width.as_f32(), window.height.as_f32());
    let (above, below) = (top - 12., h - bottom - 12.);
    let up = height > below && above > below;
    let height = height.min(if up { above } else { below }).max(MENU_ROW);
    let left = (anchor.right().as_f32() - MENU_W).min(w - MENU_W - 8.).max(8.);
    (left, if up { top - 4. - height } else { bottom + 4. }, height)
}

impl Root {
    fn open_menu_at(&mut self, anchor: Bounds<Pixels>, items: &[MenuItem], window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu = Some(Menu {
            anchor,
            items: items.iter().map(|i| (i.clone(), cx.focus_handle().tab_stop(true))).collect(),
            trap: cx.focus_handle(),
            opener: window.focused(cx),
        });
        cx.defer_in(window, |this, window, cx| {
            if let Some((_, first)) = this.open_menu.as_ref().and_then(|m| m.items.first()) {
                window.focus(first, cx);
            }
        });
        cx.notify();
    }

    /// Closes the menu and gives the focus back to the button that opened it.
    pub(crate) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opener) = self.open_menu.take().and_then(|m| m.opener) {
            window.focus(&opener, cx);
        }
        cx.notify();
    }

    pub(super) fn render_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        MENU_IS_OPEN.set(self.open_menu.is_some());
        let menu = self.open_menu.as_ref()?;
        let p = self.palette;
        let danger_at = menu.items.iter().position(|(i, _)| i.danger).filter(|i| *i > 0);
        let line_above = |i: usize| i > 0 && (menu.items[i].0.divider || danger_at == Some(i));
        let dividers = (0..menu.items.len()).filter(|i| line_above(*i)).count();
        let (left, top, height) = menu_place(menu.anchor, menu_height(menu.items.len(), dividers), window.viewport_size());
        // One highlight slides between the rows under the pointer (React's GlideGroup).
        let glide = motion::Glide::new("page.menu.glide", window, cx);
        let top_of = |i: usize| 4. + i as f32 * MENU_ROW + (1..=i).filter(|k| line_above(*k)).count() as f32 * 9.;
        let hl = glide.highlight(top_of, None, |_| MENU_ROW, &p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.));
        let mut list = div().id("page_menu_list").relative().size_full().p(px(4.)).overflow_y_scroll().on_hover(glide.leave()).child(hl);
        for (i, (item, focus)) in menu.items.iter().enumerate() {
            let feel = Feel::new(motion::key("page.menu", item.label.clone()), window, cx);
            let fx = feel.sample(window, cx);
            let fg = if item.danger { p.error_text() } else { p.ink };
            let run = item.action.clone();
            let ring = focus_ring_inside(&p);
            if line_above(i) {
                list = list.child(div().my(px(4.)).mx(px(8.)).h(px(1.)).bg(p.line));
            }
            let el = clickable(SharedString::from(format!("page_menu_{i}")), item.label.clone(), &p, cx, move |this, window, cx| {
                this.close_menu(window, cx);
                run(this, window, cx);
            });
            let slide = glide.enter(i);
            list = list.child(done(
                // `feel_on` with the hover also moving the highlight (GPUI takes one hover listener).
                el.on_hover(feel.on_hover_with(slide))
                    .on_mouse_down(MouseButton::Left, feel.on_down())
                    .on_mouse_up(MouseButton::Left, feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, feel.on_up())
                    .role(Role::MenuItem)
                    .track_focus(focus)
                    .focus_visible(move |s| s.shadow(ring))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(MENU_ROW))
                    .px(px(8.))
                    .rounded(px(8.))
                    .opacity(fx.press_opacity())
                    .text_size(px(13.))
                    .text_color(fg)
                    .child(widgets::icon(item.icon, if item.danger { fg } else { p.ink_muted }, 16.))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(item.label.clone())),
            ));
        }
        let panel = div()
            .id("page_menu_panel")
            .role(Role::Menu)
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(MENU_W))
            .h(px(height))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised) // as the sidebar's chat menu: stands off the page
            .shadow_lg()
            .occlude()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let Some(menu) = &this.open_menu else { return };
                let n = menu.items.len();
                let at = menu.items.iter().position(|(_, f)| f.is_focused(window));
                let next = match (ev.keystroke.key.as_str(), at) {
                    ("down", Some(i)) => (i + 1) % n,
                    ("up", Some(i)) => (i + n - 1) % n,
                    ("home", _) | ("down", None) => 0,
                    ("end", _) | ("up", None) => n - 1,
                    _ => return,
                };
                window.focus(&menu.items[next].1, cx);
                cx.stop_propagation();
            }))
            .child(list)
            .focus_trap("page_menu", &menu.trap)
            .with_animation("page_menu_in", Animation::new(motion::DUR_MENU).with_easing(motion::ease_snap), move |el, t| {
                el.opacity(t).top(px(top - 4. * (1. - t)))
            });
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("page_menu_backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.close_menu(window, cx))),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}

// ---------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------

struct DialogFocus {
    trap: FocusHandle,
    first: FocusHandle,
    opener: Option<FocusHandle>,
}

/// The dialog's own focus, and the control that has it first. Lives as long as the
/// dialog is on screen; after that the focus goes back to where it was.
fn dialog_focus(id: &'static str, home: FocusHandle, field: Option<FocusHandle>, window: &mut Window, cx: &mut App) -> (FocusHandle, FocusHandle) {
    let state = window.use_keyed_state(id, cx, move |window, cx| {
        cx.defer_in(window, |s: &mut DialogFocus, window, cx| {
            let first = if s.trap.contains(&s.first, window) { &s.first } else { &s.trap };
            window.focus(first, cx);
        });
        cx.on_release_in(window, move |s: &mut DialogFocus, window, cx| {
            // Unless what the dialog did already put it somewhere else. `home` has it when
            // it was in the dialog: the window gives a lost focus to the app itself.
            let now = window.focused(cx);
            let ours = now.is_none_or(|f| f == home || f == s.trap || f == s.first);
            if let Some(opener) = s.opener.take().filter(|_| ours) {
                window.focus(&opener, cx);
                // Deleting can take the opener away before it is drawn with the focus. The
                // window doesn't report that as lost, and shortcuts would stop working.
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |window, cx| {
                        if opener.is_focused(window) && !home.contains(&opener, window) {
                            window.focus(&home, cx);
                        }
                    })
                });
            }
        })
        .detach();
        DialogFocus { trap: cx.focus_handle(), first: field.unwrap_or_else(|| cx.focus_handle()), opener: window.focused(cx) }
    });
    let s = state.read(cx);
    (s.trap.clone(), s.first.clone())
}

pub(crate) struct Dialog {
    pub id: &'static str,
    pub title: SharedString,
    pub width: f32,
    /// A click beside the dialog closes it. Not once something has been typed.
    pub scrim_closes: bool,
    pub close: Act,
    /// The field in the body to start in; without one the first button of the footer has it.
    pub field: Option<FocusHandle>,
}

impl Root {
    /// A dialog over the page: title and buttons stay, the body scrolls. `footer` gets the
    /// focus handle for the control that should have the focus first.
    pub(crate) fn dialog(
        &self,
        d: Dialog,
        body: impl IntoElement,
        window: &mut Window,
        cx: &mut Context<Self>,
        footer: impl FnOnce(FocusHandle, &mut Window, &mut Context<Self>) -> Vec<AnyElement>,
    ) -> AnyElement {
        let p = self.palette;
        let (trap, first) = dialog_focus(d.id, self.focus_handle.clone(), d.field, window, cx);
        let max_h = window.viewport_size().height.as_f32() - 58.;
        let buttons = footer(first, window, cx);
        let scroll = window.use_keyed_state(SharedString::from(format!("{}_body_scroll", d.id)), cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let overflows = scroll.max_offset().y > px(0.5);
        let card = div()
            .id(d.id)
            .role(Role::Dialog)
            .aria_label(d.title.clone())
            .w(px(d.width))
            .max_h(px(max_h))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .shadow_xl()
            .occlude()
            .child(
                div()
                    .flex_none()
                    .px(px(20.))
                    .pt(px(18.))
                    .text_size(px(16.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .child(d.title.clone()),
            )
            .child({
                // A scrollbar, so a list that runs under the buttons reads as more, not as cut off.
                let area = div()
                    .id(SharedString::from(format!("{}_body", d.id)))
                    .size_full()
                    .px(px(20.))
                    .pt(px(8.))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(body);
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .min_h(px(0.))
                    .child(Scrollbar::bind_scroll_parent(area, Rc::new(scroll.clone()), ScrollbarAxis::Vertical))
                    .child(Scrollbar::vertical(&scroll))
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(20.))
                    .pt(px(16.))
                    .pb(px(20.))
                    // A line over the buttons when the body scrolls under them, as the forms have
                    // (always 1px, so showing it can't change whether the body overflows).
                    .border_t_1()
                    .border_color(if !overflows { gpui::transparent_black().into() } else if p.is_dark { p.line } else { p.line_soft })
                    .children(buttons),
            )
            .focus_trap(d.id, &trap)
            // The card rises 2px while the whole overlay fades (React's `animate-fade-in` on it).
            .with_animation(SharedString::from(format!("{}_in", d.id)), Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |el, t| {
                el.relative().top(px(2. * (1. - t)))
            });
        let (close, scrim_closes) = (d.close, d.scrim_closes);
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id(SharedString::from(format!("{}_scrim", d.id)))
                    .absolute()
                    .inset_0()
                    .bg(black().opacity(SCRIM))
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            if scrim_closes {
                                close(this, window, cx)
                            }
                        }),
                    ),
            )
            // Centered over the page, not over the sidebar.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .pl(px(if self.sidebar_open || self.view == crate::app::View::Settings { super::SIDEBAR_W } else { 0. }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .with_animation(SharedString::from(format!("{}_fade", d.id)), Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |el, t| el.opacity(t))
            .into_any_element()
    }

    /// Asks before something that can't be taken back.
    pub(crate) fn ask(&mut self, spec: Confirm, cx: &mut Context<Self>) {
        just_asked();
        self.confirm_notice = false;
        self.confirm_also = None;
        crate::ui::views::ui_set_expanded(CONFIRM_ALSO, false);
        self.confirm = Some(spec);
        cx.notify();
    }

    /// Like [`Self::ask`] with a box to tick under the question ("Also delete its 3 chats").
    /// The action reads it with [`confirm_also_ticked`].
    pub(crate) fn ask_with_also(&mut self, spec: Confirm, also: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.ask(spec, cx);
        self.confirm_also = Some(also.into());
    }

    /// Like [`Self::ask`] for a notice to accept, not something to destroy: the yes isn't red.
    pub(crate) fn ask_notice(&mut self, spec: Confirm, cx: &mut Context<Self>) {
        self.ask(spec, cx);
        self.confirm_notice = true;
    }

    pub(super) fn render_confirm(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.confirm.as_ref()?;
        let p = self.palette;
        let close = act(|this, _, cx| {
            this.confirm = None;
            cx.notify();
        });
        // The second half of a double click lands beside the window: it stays.
        let click_away = act({
            let close = close.clone();
            move |this, w, cx| if !too_soon() { close(this, w, cx) }
        });
        let mut body = div().flex().flex_col().gap(px(12.)).child(div().text_size(px(13.)).line_height(px(20.)).text_color(p.ink_soft).child(c.body.clone()));
        if let Some(label) = self.confirm_also.clone() {
            let on = confirm_also_ticked();
            let tick = div()
                .size(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(if on { p.ink } else { p.line_strong })
                .when(on, |d| d.bg(p.ink).child(widgets::icon(IconName::Check, p.paper, 12.)));
            body = body.child(done(
                clickable("confirm_also", label.clone(), &p, cx, |_, _, cx| {
                    crate::ui::views::ui_set_expanded(CONFIRM_ALSO, !confirm_also_ticked());
                    cx.notify();
                })
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(36.))
                .px(px(8.))
                .mx(px(-8.))
                .rounded(px(8.))
                .hover(move |st| st.bg(p.overlay_hover))
                .text_size(px(13.))
                .text_color(p.ink)
                .child(tick)
                .child(label),
            ));
        }
        let d = Dialog { id: "confirm", title: c.title.clone(), width: 420., scrim_closes: true, close: click_away, field: None };
        Some(self.dialog(d, body, window, cx, |first, window, cx| {
            let run = c.action.clone();
            vec![
                button("confirm_keep", c.keep.clone(), Kind::Secondary).focus(first).on(&p, window, cx, move |this, w, cx| close(this, w, cx)),
                button("confirm_yes", c.confirm.clone(), if self.confirm_notice { Kind::Primary } else { Kind::Danger }).on(&p, window, cx, move |this, window, cx| {
                    if too_soon() {
                        return;
                    }
                    this.confirm = None;
                    run(this, window, cx);
                    cx.notify();
                }),
            ]
        }))
    }
}

const CONFIRM_ALSO: &str = "confirm_also";

/// Whether the box under the open question is ticked.
pub(crate) fn confirm_also_ticked() -> bool {
    crate::ui::views::ui_expanded(CONFIRM_ALSO)
}

/// A button for something that can't be taken back: it asks in a window first.
/// Quiet itself: the red belongs on the button that really does it.
pub(crate) fn ask_button(id: impl Into<ElementId>, label: &'static str, question: Confirm, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
    widgets::button(id, label, widgets::BtnKind::Ghost, p, false, cx, move |this, _, cx| this.ask(question.clone(), cx))
}

/// Longer than the slowest double click.
const READ_TIME: Duration = Duration::from_millis(600);

thread_local! {
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// A question came up: see [`too_soon`].
pub(crate) fn just_asked() {
    ASKED.set(Some(Instant::now()));
}

/// A yes this soon after the question is the rest of a double click, not an answer.
/// It counts as asking again, so fast clicking never gets through.
pub(crate) fn too_soon() -> bool {
    let soon = ASKED.get().is_some_and(|at| at.elapsed() < READ_TIME);
    if soon {
        just_asked();
    }
    soon
}

/// A question naming the thing, what happens to what, a button that says what stays
/// ("Keep note") and one that repeats the verb ("Delete note").
#[derive(Clone)]
pub(crate) struct Confirm {
    pub title: SharedString,
    pub body: SharedString,
    pub keep: SharedString,
    pub confirm: SharedString,
    pub action: Act,
}

/// A name inside a sentence, cut so a question stays readable.
pub(crate) fn quoted(name: &str) -> String {
    let mut short: String = name.chars().take(60).collect();
    if short.len() < name.len() {
        short = format!("{}…", short.trim_end());
    }
    format!("“{short}”")
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn button_at(x: f32, y: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(32.), px(32.)))
    }

    #[test]
    fn says_how_long_ago_shortly() {
        let now = 1_766_000_000_000;
        assert_eq!(time_ago_short_at(now - 150_000, now), "3 min ago");
        assert_eq!(time_ago_short_at(now - 5 * 3_600_000, now), "5 h ago");
        assert_eq!(time_ago_short_at(now - 30 * 3_600_000, now), "yesterday");
    }

    #[test]
    fn says_how_long_ago() {
        let now = 1_766_000_000_000;
        assert_eq!(time_ago_at(now - 30_000, now), "just now");
        assert_eq!(time_ago_at((now - 150_000) / 1000, now), "2 min ago");
        assert_eq!(time_ago_at(now - 90 * 60_000, now), "an hour ago");
        assert_eq!(time_ago_at(now - 5 * 3_600_000, now), "5 hours ago");
        assert_eq!(time_ago_at(now - 30 * 3_600_000, now), "yesterday");
        assert_eq!(time_ago_at(now - 3 * 86_400_000, now), "3 days ago");
    }

    #[test]
    fn a_menu_stays_inside_the_window() {
        let window = size(px(860.), px(560.));
        let h = menu_height(3, 1);
        for y in [0., 40., 250., 400., 528.] {
            for x in [0., 400., 828.] {
                let (left, top, height) = menu_place(button_at(x, y), h, window);
                assert!(left >= 8. && left + MENU_W <= 860., "{x},{y}: left {left}");
                assert!(top >= 0. && top + height <= 560., "{x},{y}: {top}+{height}");
            }
        }
        // Under the button with its right edges in line; above it near the bottom.
        assert_eq!(menu_place(button_at(400., 100.), h, window), (432. - MENU_W, 136., h));
        assert_eq!(menu_place(button_at(400., 500.), h, window).1, 496. - h);
        // More items than fit: it gets shorter and scrolls.
        assert!(menu_place(button_at(400., 250.), 2000., window).2 < 560.);
    }

    #[test]
    fn long_names_are_cut_in_a_question() {
        assert_eq!(quoted("Trip"), "“Trip”");
        assert_eq!(quoted(&"é".repeat(80)), format!("“{}…”", "é".repeat(60)));
    }
}
