//! Secondary pages: Today, Inbox, Notes, Scheduled tasks, Projects.
//!
//! Shared page language follows the original `Page.tsx`: a 960px centered shell
//! with a 22px title + 13px subtitle, a header action row, 16px cards, list
//! rows inside one rounded group, dashed empty states, and quiet motion
//! (180ms page fade, 140ms hover color transitions, eased expands).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::app::{api_error_text, AppEvent, Root, View};
use crate::model::s;
use crate::runtime::runtime;
use crate::schedule;
use crate::theme::Palette;
use crate::ui::sidebar::rel_time;
use crate::ui::widgets::{self, BtnKind};

pub(crate) mod crew;
pub(crate) mod crew_extras;
mod finance;
mod mail;
mod meetings;
mod project_extras;
mod today_widgets;
pub(crate) mod week;

pub(crate) use finance::finance_visible;
pub(crate) use mail::MAIL_VISIBLE;

// ---------------------------------------------------------------------------
// Motion + shared visual primitives (also used by settings.rs)
// ---------------------------------------------------------------------------

/// House `ease-smooth` curve: fast start, soft landing (ease-out cubic).
pub(crate) fn ease_smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub(crate) fn lerp_color(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub(crate) fn alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

/// One-shot 180ms fade + small upward drift used for page mounts and reveals.
pub(crate) fn fade_in(el: Div, id: impl Into<ElementId>, ms: u64, rise: f32) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(ms)).with_easing(ease_smooth),
        move |el, delta| el.relative().top(px((1.0 - delta) * rise)).opacity(delta),
    )
}

/// Staggered variant of [`fade_in`]: tile `index` holds at opacity 0 for its
/// slice of the total duration, then eases in over `base_ms` with the house
/// smooth curve. Total = base + step * index, so the last tile still eases in
/// over the full base duration.
pub(crate) fn fade_in_stagger<E>(el: E, id: impl Into<ElementId>, index: usize, rise: f32) -> AnimationElement<E>
where
    E: IntoElement + Styled + 'static,
{
    let base = 200u64;
    let step = 55u64;
    let idx = index as u64;
    let total = base + step * idx;
    let start = (step * idx) as f32 / total as f32;
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(total)).with_easing(move |t| {
            let t = t.clamp(0.0, 1.0);
            if t <= start {
                0.0
            } else {
                ease_smooth((t - start) / (1.0 - start))
            }
        }),
        move |el, delta| el.relative().top(px((1.0 - delta) * rise)).opacity(delta),
    )
}

thread_local! {
    /// Per-row hover state: (generation, 0 idle | 1 hovered | 2 left).
    static HOVER_STATE: RefCell<HashMap<String, (u32, u8)>> = RefCell::new(HashMap::new());
}

/// A stateful container whose background eases between `base` and `hover`
/// (140ms, ease-smooth). The callback receives an already-id'd `Stateful<Div>`
/// and may add layout, children, click handlers and borders.
pub(crate) fn hover_bg<F>(key: String, base: Rgba, hover: Rgba, cx: &mut Context<Root>, build: F) -> AnyElement
where
    F: FnOnce(Stateful<Div>, &mut Context<Root>) -> Stateful<Div> + 'static,
{
    let (generation, state) = HOVER_STATE.with(|h| h.borrow().get(&key).copied().unwrap_or((0, 0)));
    let listen_key = key.clone();
    let el = div()
        .id(SharedString::from(format!("hb_{key}")))
        .on_hover(cx.listener(move |_this, hovered: &bool, _w, cx| {
            let mut changed = false;
            HOVER_STATE.with(|h| {
                let mut map = h.borrow_mut();
                let entry = map.entry(listen_key.clone()).or_insert((0, 0));
                if *hovered {
                    if entry.1 != 1 {
                        entry.0 = entry.0.wrapping_add(1);
                        entry.1 = 1;
                        changed = true;
                    }
                } else if entry.1 == 1 {
                    entry.0 = entry.0.wrapping_add(1);
                    entry.1 = 2;
                    changed = true;
                }
            });
            if changed {
                cx.notify();
            }
        }));
    let el = build(el, cx);
    match state {
        1 => el
            .bg(base)
            .with_animation(
                format!("hb_{key}_g{generation}_in"),
                Animation::new(Duration::from_millis(140)).with_easing(ease_smooth),
                move |el, d| el.bg(lerp_color(base, hover, d)),
            )
            .into_any_element(),
        2 => el
            .bg(base)
            .with_animation(
                format!("hb_{key}_g{generation}_out"),
                Animation::new(Duration::from_millis(140)).with_easing(ease_smooth),
                move |el, d| el.bg(lerp_color(hover, base, d)),
            )
            .into_any_element(),
        _ => el.bg(base).into_any_element(),
    }
}

/// Drop every "currently hovered" flag. Called when the page or settings tab
/// changes, so an element that was clicked while hovered and then unmounted
/// doesn't come back tinted as hovered the next time it mounts.
pub(crate) fn clear_hover_state() {
    HOVER_STATE.with(|h| {
        let mut map = h.borrow_mut();
        for entry in map.values_mut() {
            if entry.1 == 1 {
                entry.1 = 0;
            }
        }
    });
}

/// Drop the hover flag for one key (used when a row's action removes that row).
pub(crate) fn hover_reset(key: &str) {
    HOVER_STATE.with(|h| {
        if let Some(entry) = h.borrow_mut().get_mut(key) {
            if entry.1 == 1 {
                entry.1 = 0;
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Neutral,
    Success,
    Warning,
    Error,
    Info,
}

fn tone_color(tone: Tone, p: &Palette) -> Rgba {
    match tone {
        Tone::Neutral => p.ink_muted,
        Tone::Success => p.success,
        Tone::Warning => p.warning,
        Tone::Error => p.error,
        Tone::Info => p.info,
    }
}

/// 32px (md) or 40px (lg) icon tile: neutral paper chip, or a soft status tint.
pub(crate) fn icon_tile(p: &Palette, icon: IconName, tone: Tone, large: bool) -> AnyElement {
    let (size, radius, isize) = if large { (40.0, 12.0, 18.0) } else { (32.0, 9.0, 16.0) };
    let (bg, border, fg) = match tone {
        Tone::Neutral => (p.paper, p.line, p.ink_muted),
        t => {
            let c = tone_color(t, p);
            (alpha(c, 0.10), alpha(c, 0.25), c)
        }
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(radius))
        .border_1()
        .border_color(border)
        .bg(bg)
        .child(widgets::icon(icon, fg, isize))
        .into_any_element()
}

/// Status pill: tinted background and hairline, words stay ink, small dot carries the tone.
pub(crate) fn badge(p: &Palette, label: &str, tone: Tone) -> AnyElement {
    let (bg, border, dot) = match tone {
        Tone::Neutral => (p.paper, p.line, None),
        Tone::Success => (alpha(p.success, 0.10), alpha(p.success, 0.30), Some(p.success)),
        Tone::Warning => (alpha(p.warning, 0.10), alpha(p.warning, 0.35), Some(p.warning)),
        Tone::Error => (alpha(p.error, 0.10), alpha(p.error, 0.30), Some(p.error)),
        Tone::Info => (alpha(p.info, 0.10), alpha(p.info, 0.30), Some(p.info)),
    };
    let mut el = div()
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .h(px(18.))
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink);
    if let Some(c) = dot {
        el = el.child(div().flex_none().size(px(6.)).rounded_full().bg(c));
    }
    el.child(label.to_string()).into_any_element()
}

/// Section heading: 13px semibold ink + count in ink-faint, optional one-line description.
pub(crate) fn section_heading(p: &Palette, title: &str, count: Option<usize>, description: Option<&str>) -> AnyElement {
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(6.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(title.to_string()))
                .when_some(count, |d, c| {
                    d.child(div().text_size(px(13.)).text_color(p.ink_faint).child(c.to_string()))
                }),
        );
    if let Some(desc) = description {
        col = col.child(
            div()
                .max_w(px(600.))
                .text_size(px(12.5))
                .line_height(px(19.))
                .text_color(p.ink_muted)
                .child(desc.to_string()),
        );
    }
    col.into_any_element()
}

/// Parchment segmented control: ink overlay track, paper pill on the active option.
pub(crate) fn segmented<V: Clone + PartialEq + 'static>(
    id: &'static str,
    options: &[(V, &'static str, Option<usize>)],
    selected: &V,
    p: &Palette,
    cx: &mut Context<Root>,
    on_select: impl Fn(&mut Root, V, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    type SegCb<V> = Rc<dyn Fn(&mut Root, V, &mut Window, &mut Context<Root>)>;
    let cb: SegCb<V> = Rc::new(on_select);
    let track = p.paper.blend(p.overlay_selected);
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .p(px(2.))
        .rounded(px(8.))
        .bg(track);
    for (i, (value, label, count)) in options.iter().enumerate() {
        let v = value.clone();
        let active = &v == selected;
        let cb2 = cb.clone();
        let mut item = div()
            .id(SharedString::from(format!("{id}_{i}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(12.))
            .whitespace_nowrap()
            .cursor_pointer()
            .when(active, |d| {
                d.bg(p.paper)
                    .text_color(p.ink)
                    .font_weight(FontWeight::MEDIUM)
                    .shadow_sm()
            })
            .when(!active, |d| {
                d.text_color(p.ink_soft)
                    .hover(move |s| s.bg(p.overlay_hover).text_color(p.ink))
                    .active(move |s| s.bg(p.overlay_selected))
            })
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| cb2(this, v.clone(), window, cx)))
            .child(label.to_string());
        if let Some(c) = count {
            item = item.child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(p.ink_faint)
                    .child(c.to_string()),
            );
        }
        row = row.child(item);
    }
    row.into_any_element()
}

/// Two-step destructive button: "Delete" asks once more inline before running.
pub(crate) fn confirm_delete_button<F>(
    id: String,
    confirm_key: String,
    label: &'static str,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> Vec<AnyElement>
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    confirm_action_button(id, confirm_key, label, "Confirm delete", p, cx, f)
}

/// Two-step destructive button with its own wording for the second step
/// (e.g. "Disconnect" then "Yes, disconnect").
pub(crate) fn confirm_action_button<F>(
    id: String,
    confirm_key: String,
    label: &'static str,
    confirm_label: &'static str,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> Vec<AnyElement>
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    if ui_expanded(&confirm_key) {
        let key = confirm_key.clone();
        vec![
            widgets::button(
                format!("{id}_confirm"),
                confirm_label,
                BtnKind::Danger,
                p,
                false,
                cx,
                move |this, window, cx| {
                    ui_set_expanded(&key, false);
                    f(this, window, cx);
                },
            ),
            widgets::button(format!("{id}_cancel"), "Cancel", BtnKind::Ghost, p, false, cx, move |_this, _w, cx| {
                ui_set_expanded(&confirm_key, false);
                cx.notify();
            }),
        ]
    } else {
        let key = confirm_key.clone();
        vec![widgets::button(format!("{id}_ask"), label, BtnKind::Danger, p, false, cx, move |_this, _w, cx| {
            ui_set_expanded(&key, true);
            cx.notify();
        })]
    }
}

/// Button kinds for [`vbtn`], matching the `Button` component in Page.tsx:
/// primary ink-on-paper, secondary paper with a hairline, danger ink on an
/// error tint, ghost bare.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VBtn {
    Primary,
    Secondary,
    Danger,
    Ghost,
}

/// Icon + label button with a 140ms eased hover fill and press feedback.
/// `key` must be unique among mounted buttons.
fn vbtn<F>(
    key: impl Into<String>,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    kind: VBtn,
    disabled: bool,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    let label: SharedString = label.into();
    let clear = alpha(p.paper, 0.0);
    let (bg, fg, border, hover, pressed) = match kind {
        VBtn::Primary => (p.ink, p.paper, p.ink, p.ink_soft, p.ink_soft),
        VBtn::Secondary => (p.paper, p.ink, p.line, p.paper.blend(p.overlay_hover), p.paper.blend(p.overlay_selected)),
        VBtn::Danger => (alpha(p.error, 0.10), p.ink, alpha(p.error, 0.5), alpha(p.error, 0.16), alpha(p.error, 0.22)),
        VBtn::Ghost => (clear, p.ink_soft, clear, p.paper.blend(p.overlay_hover), p.paper.blend(p.overlay_selected)),
    };
    let (hover, pressed) = if disabled { (bg, bg) } else { (hover, pressed) };
    hover_bg(key.into(), bg, hover, cx, move |el, cx| {
        let mut el = el
            .flex()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(32.))
            .px(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .whitespace_nowrap();
        if let Some(ic) = icon {
            el = el.child(widgets::icon(ic, fg, 14.));
        }
        el = el.child(label);
        if disabled {
            el.opacity(0.4)
        } else {
            el.cursor_pointer()
                .active(move |s| s.bg(pressed).opacity(0.94))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
        }
    })
}

/// Small ghost icon button used inside rows and headers (28px, 7px radius,
/// eased hover fill, press feedback).
fn row_icon_btn<F>(key: impl Into<String>, icon: IconName, p: &Palette, cx: &mut Context<Root>, f: F) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    let base = alpha(p.paper, 0.0);
    let hover = p.paper.blend(p.overlay_hover);
    hover_bg(key.into(), base, hover, cx, move |el, cx| {
        el.flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(7.))
            .cursor_pointer()
            .active(move |s| s.bg(p.overlay_selected))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
            .child(widgets::icon(icon, p.ink_faint, 15.))
    })
}

/// Bordered square icon button (header actions like Refresh): 32px, 8px
/// radius, paper surface, eased hover fill, press feedback.
fn square_icon_btn<F>(key: impl Into<String>, icon: IconName, p: &Palette, cx: &mut Context<Root>, f: F) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    let bg = p.paper;
    let hover = p.paper.blend(p.overlay_hover);
    let pressed = p.paper.blend(p.overlay_selected);
    hover_bg(key.into(), bg, hover, cx, move |el, cx| {
        el.flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .cursor_pointer()
            .active(move |s| s.bg(pressed).opacity(0.94))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
            .child(widgets::icon(icon, p.ink_muted, 16.))
    })
}

// ---------------------------------------------------------------------------
// Page-local UI state (thread local: survives renders without touching Root)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ViewUi {
    expanded: HashMap<String, bool>,
    inbox_tab: u8,
    sched_filter: u8,
    notes_search: Option<Entity<InputState>>,
    projects_search: Option<Entity<InputState>>,
    meetings_search: Option<Entity<InputState>>,
    /// The meetings search the list was last fetched for.
    meetings_last_query: String,
    mail_search: Option<Entity<InputState>>,
    /// The mail search the list was last fetched for.
    mail_last_query: String,
    /// (note id, title, body) as last loaded/saved, to derive "Unsaved changes"
    /// without a Root field.
    note_snapshot: Option<(String, String, String)>,
    /// Whether the note title/body inputs have been observed (once) so typing
    /// re-renders the editor status line.
    note_observed: bool,
}

thread_local! {
    static VIEW_UI: RefCell<ViewUi> = RefCell::new(ViewUi::default());
}

pub(crate) fn ui_expanded(key: &str) -> bool {
    VIEW_UI.with(|u| u.borrow().expanded.get(key).copied().unwrap_or(false))
}

pub(crate) fn ui_set_expanded(key: &str, val: bool) {
    VIEW_UI.with(|u| {
        u.borrow_mut().expanded.insert(key.to_string(), val);
    });
}

fn ui_toggle(key: &str) -> bool {
    VIEW_UI.with(|u| {
        let mut b = u.borrow_mut();
        let cur = b.expanded.get(key).copied().unwrap_or(false);
        b.expanded.insert(key.to_string(), !cur);
        !cur
    })
}

fn ui_inbox_tab() -> u8 {
    VIEW_UI.with(|u| u.borrow().inbox_tab)
}

fn ui_set_inbox_tab(v: u8) {
    VIEW_UI.with(|u| u.borrow_mut().inbox_tab = v);
}

fn ui_sched_filter() -> u8 {
    VIEW_UI.with(|u| u.borrow().sched_filter)
}

fn ui_set_sched_filter(v: u8) {
    VIEW_UI.with(|u| u.borrow_mut().sched_filter = v);
}

/// A search input cached in page-local state (0 notes, 2 meetings, 3 mail,
/// else projects); observing it re-renders the page.
fn cached_search_input(kind: u8, placeholder: &'static str, window: &mut Window, cx: &mut Context<Root>) -> Entity<InputState> {
    let existing = VIEW_UI.with(|u| {
        let b = u.borrow();
        match kind {
            0 => b.notes_search.clone(),
            2 => b.meetings_search.clone(),
            3 => b.mail_search.clone(),
            _ => b.projects_search.clone(),
        }
    });
    if let Some(e) = existing {
        return e;
    }
    let entity = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    cx.observe(&entity, |_this, _e, cx| cx.notify()).detach();
    VIEW_UI.with(|u| {
        let mut b = u.borrow_mut();
        match kind {
            0 => b.notes_search = Some(entity.clone()),
            2 => b.meetings_search = Some(entity.clone()),
            3 => b.mail_search = Some(entity.clone()),
            _ => b.projects_search = Some(entity.clone()),
        }
    });
    entity
}

// ---------------------------------------------------------------------------
// Date helpers
// ---------------------------------------------------------------------------

fn parse_meeting_dt(iso: &str) -> Option<chrono::DateTime<chrono::Local>> {
    use chrono::TimeZone;
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(iso) {
        return Some(dt.with_timezone(&chrono::Local));
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(iso, fmt) {
            if let Some(dt) = chrono::Local.from_local_datetime(&naive).single() {
                return Some(dt);
            }
        }
    }
    None
}

fn clock_of(iso: &str) -> String {
    parse_meeting_dt(iso).map(|d| d.format("%H:%M").to_string()).unwrap_or_default()
}

fn time_of_ms(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let ms = if ms > 10_000_000_000 { ms } else { ms * 1000 };
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

/// "Sat, Dec 20, 14:30" for a meeting reference's start (empty if unparseable).
fn meeting_label(m: &Value) -> String {
    let start = s(m, "start");
    parse_meeting_dt(&start)
        .map(|d| d.format("%a, %b %-d, %H:%M").to_string())
        .unwrap_or_default()
}

fn is_today_ms(ms: i64) -> bool {
    if ms <= 0 {
        return false;
    }
    let ms = if ms > 10_000_000_000 { ms } else { ms * 1000 };
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).date_naive() == chrono::Local::now().date_naive())
        .unwrap_or(false)
}

impl Root {
    // -----------------------------------------------------------------------
    // Shell helpers
    // -----------------------------------------------------------------------

    /// `PageShell`: centered 960px column, px-6 pt-8 pb-16, 22px title + 13px
    /// subtitle, optional right-hand actions and toolbar, 180ms mount fade.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn page_shell_full(
        &self,
        scroll_id: &'static str,
        title: &str,
        subtitle: &str,
        actions: Option<AnyElement>,
        toolbar: Option<AnyElement>,
        content: AnyElement,
    ) -> AnyElement {
        let p = self.palette;
        let mut header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(px(12.))
            .w_full()
            .mb(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(0.))
                    .when(!title.is_empty(), |d| d.child(widgets::page_title(title, &p)))
                    .when(!subtitle.is_empty(), |d| d.child(widgets::page_subtitle(subtitle, &p))),
            );
        if let Some(actions) = actions {
            header = header.child(div().flex().flex_row().items_center().gap(px(6.)).flex_none().child(actions));
        }
        let mut col = div()
            .w_full()
            .max_w(px(960.))
            .flex()
            .flex_col()
            .px(px(24.))
            .pt(px(32.))
            .pb(px(64.))
            .child(header);
        if let Some(toolbar) = toolbar {
            col = col.child(div().w_full().mb(px(16.)).child(toolbar));
        }
        let col = col.child(content);
        div()
            .id(scroll_id)
            // Not a flex box: that would pin the page to the window's height and stop it scrolling.
            .flex_1()
            .min_h(px(0.))
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(fade_in(col, format!("page_in_{scroll_id}"), 180, 8.0)),
            )
            .into_any_element()
    }

    /// Wide variant of the page shell for Home (upstream TodayPage: `max-w-[1180px]`,
    /// `px-6 pt-8 pb-16`, 22px semibold title + 13px ink-soft summary).
    #[allow(clippy::too_many_arguments)]
    fn pages_shell_wide(
        &self,
        scroll_id: &'static str,
        title: &str,
        subtitle: &str,
        actions: Option<AnyElement>,
        toolbar: Option<AnyElement>,
        content: AnyElement,
        max_w: f32,
    ) -> AnyElement {
        let p = self.palette;
        let mut header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(px(12.))
            .w_full()
            .mb(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(title.to_string()),
                    )
                    .when(!subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(19.))
                                .text_color(p.ink_soft)
                                .child(subtitle.to_string()),
                        )
                    }),
            );
        if let Some(actions) = actions {
            header = header.child(div().flex().flex_row().items_center().gap(px(6.)).flex_none().child(actions));
        }
        let mut col = div()
            .w_full()
            .max_w(px(max_w))
            .flex()
            .flex_col()
            .px(px(24.))
            .pt(px(32.))
            .pb(px(64.))
            .child(header);
        if let Some(toolbar) = toolbar {
            col = col.child(div().w_full().mb(px(16.)).child(toolbar));
        }
        let col = col.child(content);
        div()
            .id(scroll_id)
            // Not a flex box: that would pin the page to the window's height and stop it scrolling.
            .flex_1()
            .min_h(px(0.))
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(fade_in(col, format!("page_in_{scroll_id}"), 180, 8.0)),
            )
            .into_any_element()
    }

    /// Dashed EmptyState: icon tile, 13.5px semibold sentence, short body, optional action.
    fn empty_state(&self, icon: IconName, title: &str, body: &str, action: Option<AnyElement>) -> AnyElement {
        let p = self.palette;
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_center()
            .gap(px(4.))
            .py(px(52.))
            .px(px(24.))
            .rounded(px(16.))
            .border_1()
            .border_dashed()
            .border_color(p.line_strong)
            .child(icon_tile(&p, icon, Tone::Neutral, true))
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .child(title.to_string()),
            )
            .when(!body.is_empty(), |d| {
                d.child(
                    div()
                        .max_w(px(420.))
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(p.ink_muted)
                        .text_center()
                        .child(body.to_string()),
                )
            })
            .when_some(action, |d, a| d.child(div().mt(px(14.)).child(a)))
            .into_any_element()
    }

    pub(crate) fn stat_tile(&self, label: &str, value: String, hint: &str, color: Rgba) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(160.))
            .gap(px(5.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_none().size(px(7.)).rounded_full().bg(color))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink_muted)
                            .child(label.to_string()),
                    ),
            )
            .child(div().text_size(px(24.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(value))
            .child(div().text_size(px(11.5)).text_color(p.ink_muted).child(hint.to_string()))
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Today
    // -----------------------------------------------------------------------

    fn refresh_today(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api.list_today().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::TodayLoaded(r)).await;
        });
    }

    /// Small quick-prompt chip on the ink lead card.
    fn pages_today_chip(&self, label: &'static str, prompt: &'static str, cx: &mut Context<Root>) -> AnyElement {
        let p = self.palette;
        let clear = alpha(p.paper, 0.0);
        let hover = alpha(p.paper, 0.10);
        let pressed = alpha(p.paper, 0.16);
        hover_bg(format!("today_chip_{label}"), clear, hover, cx, move |el, cx| {
            el.flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(10.))
                .rounded_full()
                .border_1()
                .border_color(alpha(p.paper, 0.20))
                .text_size(px(12.))
                .text_color(alpha(p.paper, 0.86))
                .cursor_pointer()
                .active(move |s| s.bg(pressed))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                    clear_hover_state();
                    this.composer.update(cx, |state, cx| state.set_value(prompt, window, cx));
                    this.new_chat(cx);
                    this.open_view(View::Chat, window, cx);
                }))
                .child(widgets::icon(IconName::Sparkles, alpha(p.paper, 0.6), 12.))
                .child(label.to_string())
        })
    }

    /// One of the three counts on the ink lead card (TodayCard `Count`).
    fn today_count_box(
        &self,
        key: &str,
        value: String,
        label: &str,
        target: Option<View>,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        let p = self.palette;
        let base = alpha(p.paper, 0.0);
        let hover = alpha(p.paper, 0.10);
        let pressed = alpha(p.paper, 0.16);
        let label = label.to_string();
        hover_bg(format!("today_count_{key}"), base, hover, cx, move |el, cx| {
            let mut el = el
                .flex()
                .flex_col()
                .items_start()
                .justify_center()
                .gap(px(4.))
                .min_w(px(88.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .child(
                    div()
                        .text_size(px(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(28.))
                        .text_color(p.paper)
                        .child(value.clone()),
                )
                .child(div().text_size(px(12.)).line_height(px(16.)).text_color(alpha(p.paper, 0.8)).child(label));
            if let Some(target) = target {
                el = el
                    .cursor_pointer()
                    .active(move |s| s.bg(pressed))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                        clear_hover_state();
                        this.open_view(target, window, cx);
                    }));
            }
            el
        })
    }

    /// Compact bento tile with a title and one large number; opens `target`.
    fn today_count_tile(
        &self,
        key: &str,
        title: &str,
        value: String,
        label: &str,
        target: View,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        let p = self.palette;
        let base = p.paper_raised;
        let hover = p.paper_raised.blend(p.overlay_hover);
        let title = title.to_string();
        let label = label.to_string();
        hover_bg(format!("today_tile_{key}"), base, hover, cx, move |el, cx| {
            el.flex()
                .flex_col()
                .flex_1()
                .min_w(px(150.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.line)
                .hover(move |s| s.border_color(p.line_strong))
                .cursor_pointer()
                .active(move |s| s.opacity(0.94))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                    clear_hover_state();
                    this.open_view(target, window, cx);
                }))
                .child(today_tile_head(&p, &title, None))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .px(px(14.))
                        .pb(px(14.))
                        .child(
                            div()
                                .text_size(px(30.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_height(px(34.))
                                .text_color(p.ink)
                                .child(value.clone()),
                        )
                        .child(div().text_size(px(12.)).line_height(px(17.)).text_color(p.ink_soft).child(label)),
                )
        })
    }

    pub(crate) fn render_today(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let name = self
            .today
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.user.as_ref().and_then(|u| u.get("name").and_then(Value::as_str).map(str::to_string)))
            .unwrap_or_else(|| "there".into());
        let now_dt = chrono::Local::now();
        let hour = now_dt.format("%H").to_string().parse::<u32>().unwrap_or(9);
        let greeting = if hour < 5 {
            "Good evening"
        } else if hour < 12 {
            "Good morning"
        } else if hour < 18 {
            "Good afternoon"
        } else {
            "Good evening"
        };
        let date_line = now_dt.format("%A, %B %-d").to_string();
        let now_ms = self
            .today
            .get("now_ms")
            .and_then(Value::as_i64)
            .unwrap_or_else(|| now_dt.timestamp_millis());

        let meetings = self.today.get("meetings").and_then(Value::as_array).cloned().unwrap_or_default();
        let runs = self
            .today
            .get("overnight")
            .and_then(|o| o.get("runs"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // Mail parts of Home show only while Mail is on and Gmail is connected.
        let mail_connected = MAIL_VISIBLE && self.today.pointer("/mail/connected").and_then(Value::as_bool).unwrap_or(false);
        let waiting = if mail_connected {
            self.today.get("waiting").and_then(Value::as_array).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        let unread = self.today.get("inbox_unread").and_then(Value::as_u64).unwrap_or(0);
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let active_tasks = tasks
            .iter()
            .filter(|t| t.get("enabled").and_then(Value::as_bool).unwrap_or(true))
            .count();
        let needs_look = runs
            .iter()
            .filter(|r| r.get("status").and_then(Value::as_str).map(|v| v != "done").unwrap_or(false))
            .count();

        // Next meeting that is on now or still to come, plus how many are left today.
        let mut next_up: Option<(String, String, String, bool)> = None;
        for m in &meetings {
            let all_day = m.get("all_day").and_then(Value::as_bool).unwrap_or(false);
            if all_day {
                continue;
            }
            let start = pick_str(m, &["start"]).unwrap_or_default();
            let end = pick_str(m, &["end"]).unwrap_or_default();
            let (Some(sdt), Some(edt)) = (parse_meeting_dt(&start), parse_meeting_dt(&end)) else {
                continue;
            };
            let sm = sdt.timestamp_millis();
            let em = edt.timestamp_millis();
            let title = pick_str(m, &["title"]).unwrap_or_else(|| "Meeting".into());
            if sm <= now_ms && now_ms < em {
                next_up = Some((title, sdt.format("%H:%M").to_string(), edt.format("%H:%M").to_string(), true));
                break;
            }
            if sm > now_ms {
                next_up = Some((title, sdt.format("%H:%M").to_string(), edt.format("%H:%M").to_string(), false));
                break;
            }
        }
        let left_count = meetings
            .iter()
            .filter(|m| {
                if m.get("all_day").and_then(Value::as_bool).unwrap_or(false) {
                    return true;
                }
                let start = pick_str(m, &["start"]).unwrap_or_default();
                let end = pick_str(m, &["end"]).unwrap_or_default();
                match (parse_meeting_dt(&start), parse_meeting_dt(&end)) {
                    (_, Some(e)) => e.timestamp_millis() > now_ms,
                    (Some(st), None) => st.timestamp_millis() + 30 * 60_000 > now_ms,
                    _ => true,
                }
            })
            .count();

        // One-line summary: date, then the fact worth knowing first.
        let mut subtitle = format!("{date_line}.");
        if self.today_loaded {
            match &next_up {
                Some((title, _, _, true)) => subtitle.push_str(&format!(" {title} is on now.")),
                Some((title, time, _, false)) => subtitle.push_str(&format!(" Next up: {title} at {time}.")),
                None if !meetings.is_empty() => subtitle.push_str(" No more meetings today."),
                _ => {}
            }
            if needs_look == 1 {
                subtitle.push_str(" One overnight job needs a look.");
            } else if needs_look > 1 {
                subtitle.push_str(&format!(" {needs_look} overnight jobs need a look."));
            }
        }

        // Header actions: "Add to Home" (prefills a widget request in a new chat)
        // and a Refresh icon button.
        let actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(vbtn(
                "today_add_home",
                Some(IconName::Plus),
                "Add to Home",
                VBtn::Secondary,
                false,
                &p,
                cx,
                |this, window, cx| {
                    clear_hover_state();
                    this.composer
                        .update(cx, |state, cx| state.set_value("Make a widget for my Home page: ", window, cx));
                    this.new_chat(cx);
                    this.open_view(View::Chat, window, cx);
                },
            ))
            .child(square_icon_btn("today_refresh", IconName::RefreshCw, &p, cx, |this, _w, cx| {
                this.refresh_today();
                cx.notify();
            }))
            .into_any_element();

        // Lead card (ink): what's next, three counts, and the Ask box.
        let (kicker, big) = match &next_up {
            Some((_, _, e_clock, true)) => (format!("On now, until {e_clock}"), "Now".to_string()),
            Some((_, s_clock, _, false)) => ("Next up".to_string(), s_clock.clone()),
            None => ("Rest of today".to_string(), "Nothing scheduled".to_string()),
        };
        let mut lead_left = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(220.))
            .child(div().text_size(px(13.)).text_color(alpha(p.paper, 0.8)).child(kicker));
        if let Some((title, _, _, _)) = &next_up {
            lead_left = lead_left
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(38.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(42.))
                        .text_color(p.paper)
                        .child(big),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.paper)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(title.clone()),
                );
        } else {
            lead_left = lead_left
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(30.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(36.))
                        .text_color(p.paper)
                        .child(big),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(13.))
                        .text_color(alpha(p.paper, 0.8))
                        .child("Your calendar is clear."),
                );
        }
        let counts = div()
            .flex()
            .flex_row()
            .flex_none()
            .gap(px(4.))
            .child(self.today_count_box(
                "meetings",
                left_count.to_string(),
                if left_count == 1 { "meeting left" } else { "meetings left" },
                None,
                cx,
            ))
            .child(self.today_count_box(
                "jobs",
                active_tasks.to_string(),
                if active_tasks == 1 { "job today" } else { "jobs today" },
                Some(View::Scheduled),
                cx,
            ))
            .child(self.today_count_box("inbox", unread.to_string(), "in Inbox", Some(View::Inbox), cx));

        let ask = hover_bg("today_ask".into(), p.paper, p.paper.blend(p.overlay_hover), cx, move |el, cx| {
            el.flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .w_full()
                .rounded(px(12.))
                .p(px(4.))
                .pl(px(12.))
                .cursor_pointer()
                .active(move |s| s.opacity(0.94))
                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                    clear_hover_state();
                    this.new_chat(cx);
                    this.open_view(View::Chat, window, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(13.5))
                        .text_color(p.ink_muted)
                        .child("Ask zWork anything"),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .rounded(px(8.))
                        .bg(p.ink)
                        .child(widgets::icon(IconName::ArrowUp, p.paper, 16.)),
                )
        });
        let chips = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(self.pages_today_chip("Plan my day", "Plan my day around my meetings and tasks.", cx))
            .child(self.pages_today_chip("Catch me up", "Catch me up on what happened while I was away.", cx))
            .child(self.pages_today_chip("Check my inbox", "What is waiting for me in my inbox?", cx));
        let lead = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .p(px(16.))
            .rounded(px(16.))
            .bg(p.ink)
            .text_color(p.paper)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap(px(16.))
                    .w_full()
                    .child(lead_left)
                    .child(counts),
            )
            .child(ask)
            .child(chips);

        // Meetings tile.
        let mut meetings_tile = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(300.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .overflow_hidden()
            .child(today_tile_head(
                &p,
                "Meetings",
                if left_count > 0 { Some(format!("{left_count} to go")) } else { None },
            ));
        if meetings.is_empty() {
            meetings_tile = meetings_tile.child(today_empty_line(&p, "Nothing on your calendar today."));
        } else {
            let total = meetings.len();
            let mut rows = div()
                .flex()
                .flex_col()
                .w_full()
                .border_t_1()
                .border_color(p.line_soft);
            for (i, m) in meetings.iter().enumerate() {
                let title = pick_str(m, &["title", "summary", "subject"]).unwrap_or_else(|| "Meeting".into());
                let all_day = m.get("all_day").and_then(Value::as_bool).unwrap_or(false);
                let start = pick_str(m, &["start"]).unwrap_or_default();
                let end = pick_str(m, &["end"]).unwrap_or_default();
                let location = pick_str(m, &["location"]).unwrap_or_default();
                let attendees = m.get("attendees").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                let (when, is_now, past) = if all_day {
                    ("All day".to_string(), false, false)
                } else {
                    let st = parse_meeting_dt(&start);
                    let en = parse_meeting_dt(&end);
                    let s_clock = clock_of(&start);
                    let when = if s_clock.is_empty() {
                        pick_str(m, &["when", "time", "start_time"]).unwrap_or_else(|| "Today".into())
                    } else {
                        s_clock
                    };
                    let (now, past) = match (&st, &en) {
                        (Some(a), Some(b)) => (
                            a.timestamp_millis() <= now_ms && now_ms < b.timestamp_millis(),
                            b.timestamp_millis() <= now_ms,
                        ),
                        (Some(a), None) => (a.timestamp_millis() <= now_ms, false),
                        _ => (false, false),
                    };
                    (when, now, past)
                };
                let mut who: Vec<String> = Vec::new();
                if attendees > 0 {
                    who.push(format!("{attendees} {}", if attendees == 1 { "person" } else { "people" }));
                }
                if !location.is_empty() {
                    who.push(location.clone());
                }
                let sub = if who.is_empty() { "Just you".to_string() } else { who.join(", ") };
                let is_last = i + 1 == total;
                // "Prep me for this": a brief from mail and past notes, before it starts.
                let has_past = m.get("past_notes").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
                let prep = (!past && (mail_connected || has_past)).then(|| {
                    let busy = Root::today_prep_busy(&s(m, "id"));
                    let meeting = m.clone();
                    vbtn(
                        format!("today_prep_{i}"),
                        Some(IconName::Sparkles),
                        if busy { "Preparing…" } else { "Prep me for this" },
                        VBtn::Ghost,
                        busy,
                        &p,
                        cx,
                        move |this, _w, cx| this.today_prep(&meeting, cx),
                    )
                });
                let row = hover_bg(
                    format!("today_meeting_{i}"),
                    p.paper_raised,
                    p.paper_raised.blend(p.overlay_hover),
                    cx,
                    move |el, _cx| {
                        el.flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .py(px(8.))
                            .pl(px(14.))
                            .pr(px(14.))
                            .when(!is_last, |d| d.border_b_1().border_color(p.line_soft))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(56.))
                                    .text_size(px(12.))
                                    .text_color(if past { p.ink_soft } else { p.ink })
                                    .child(when.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.))
                                            .w_full()
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if past { p.ink_soft } else { p.ink })
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .child(title.clone()),
                                            )
                                            .when(is_now, |d| d.child(badge(&p, "Now", Tone::Success))),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.ink_soft)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(sub.clone()),
                                    ),
                            )
                            .children(prep)
                    },
                );
                rows = rows.child(row);
            }
            meetings_tile = meetings_tile.child(rows);
        }

        // Compact count tiles beside Meetings.
        let right_col = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(12.))
            .flex_1()
            .min_w(px(300.))
            .child(
                self.today_count_tile(
                    "inbox",
                    "Inbox",
                    unread.to_string(),
                    if unread == 0 {
                        "no unread messages from zWork"
                    } else if unread == 1 {
                        "unread message from zWork"
                    } else {
                        "unread messages from zWork"
                    },
                    View::Inbox,
                    cx,
                ),
            )
            .child(self.today_count_tile(
                "scheduled",
                "Scheduled",
                active_tasks.to_string(),
                match (tasks.is_empty(), active_tasks) {
                    (true, _) => "no recurring tasks yet",
                    (_, 1) => "task running on a schedule",
                    _ => "tasks running on a schedule",
                },
                View::Scheduled,
                cx,
            ));
        let bento = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(12.))
            .w_full()
            .child(fade_in_stagger(meetings_tile, "today_tile_meetings", 1, 10.0))
            .child(fade_in_stagger(right_col, "today_tile_counts", 2, 10.0));

        // Overnight tile.
        let overnight_label = self
            .today
            .get("overnight")
            .and_then(|o| o.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("Overnight")
            .to_string();
        let mut overnight_tile = div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .overflow_hidden()
            .child(today_tile_head(
                &p,
                &overnight_label,
                if runs.is_empty() { None } else { Some(runs.len().to_string()) },
            ));
        if runs.is_empty() {
            overnight_tile = overnight_tile
                .child(today_empty_line(&p, "No scheduled jobs ran. Jobs you schedule report here the next morning."));
        } else {
            let total = runs.len();
            let mut rows = div()
                .flex()
                .flex_col()
                .w_full()
                .border_t_1()
                .border_color(p.line_soft);
            for (i, r) in runs.iter().enumerate() {
                let task_id = pick_str(r, &["task_id", "id"]).unwrap_or_else(|| format!("run{i}"));
                let title = pick_str(r, &["title", "task_title", "label"]).unwrap_or_else(|| "Run".into());
                let status = pick_str(r, &["status", "state"]).unwrap_or_default();
                let headline = pick_str(r, &["headline"]).unwrap_or_default();
                let summary = pick_str(r, &["summary"]).unwrap_or_default();
                let ran_at = r.get("ran_at").and_then(Value::as_i64).unwrap_or(0);
                let (tone, status_label, icon) = match status.as_str() {
                    "done" => (Tone::Success, "Done", IconName::Check),
                    "needs_you" => (Tone::Warning, "Needs your OK", IconName::Moon),
                    "failed" => (Tone::Error, "Didn't finish", IconName::TriangleAlert),
                    _ => (Tone::Neutral, "Ran", IconName::Moon),
                };
                let exp_key = format!("run_{task_id}");
                let expanded = ui_expanded(&exp_key);
                let k1 = exp_key.clone();
                let k2 = exp_key.clone();
                let meta = if headline.is_empty() {
                    time_of_ms(ran_at)
                } else {
                    let clock = time_of_ms(ran_at);
                    if clock.is_empty() {
                        headline.clone()
                    } else {
                        format!("{clock}, {headline}")
                    }
                };
                let is_last = i + 1 == total;
                let row = hover_bg(
                    format!("today_run_{task_id}"),
                    p.paper_raised,
                    p.paper_raised.blend(p.overlay_hover),
                    cx,
                    move |el, cx| {
                        let mut el = el
                            .flex()
                            .flex_col()
                            .w_full()
                            .when(!is_last, |d| d.border_b_1().border_color(p.line_soft));
                        let head = div()
                            .id(SharedString::from(format!("today_run_head_{k1}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .px(px(14.))
                            .py(px(10.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                                ui_toggle(&k1);
                                cx.notify();
                            }))
                            .child(icon_tile(&p, icon, tone, false))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.ink)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(title.clone()),
                                    )
                                    .when(!meta.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(p.ink_soft)
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(meta.clone()),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .flex_none()
                                    .child(badge(&p, status_label, tone))
                                    .child(widgets::icon(
                                        if expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                                        p.ink_faint,
                                        14.,
                                    )),
                            );
                        el = el.child(head);
                        if expanded {
                            let mut body = div()
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .pl(px(58.))
                                .pr(px(14.))
                                .pb(px(14.));
                            if !summary.is_empty() {
                                body = body.child(
                                    div()
                                        .max_w(px(680.))
                                        .text_size(px(13.))
                                        .line_height(px(20.))
                                        .text_color(p.ink_soft)
                                        .whitespace_normal()
                                        .child(summary.clone()),
                                );
                            }
                            let primary = status == "needs_you";
                            body = body.child(div().flex().flex_row().flex_wrap().gap(px(8.)).child(vbtn(
                                format!("run_open_inbox_{task_id}"),
                                None,
                                "Open in Inbox",
                                if primary { VBtn::Primary } else { VBtn::Secondary },
                                false,
                                &p,
                                cx,
                                |this, window, cx| {
                                    clear_hover_state();
                                    this.open_view(View::Inbox, window, cx);
                                },
                            )));
                            el = el.child(fade_in(body, format!("run_exp_{k2}"), 180, 4.0));
                        }
                        el
                    },
                );
                rows = rows.child(row);
            }
            overnight_tile = overnight_tile.child(rows);
        }

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(fade_in_stagger(lead, "today_tile_lead", 0, 10.0))
            .child(bento)
            .child(fade_in_stagger(overnight_tile, "today_tile_overnight", 4, 10.0));

        // Waiting on you.
        if mail_connected {
            let mut rows: Vec<AnyElement> = Vec::new();
            let can_send = self.today.get("can_send").and_then(Value::as_bool).unwrap_or(false);
            let total = waiting.len();
            for (i, w) in waiting.iter().enumerate() {
                let thread_id = s(w, "thread_id");
                let from_name = pick_str(w, &["from_name"]).unwrap_or_default();
                let from_addr = pick_str(w, &["from_addr"]).unwrap_or_default();
                let who = if from_name.is_empty() { from_addr.clone() } else { from_name.clone() };
                let subject = pick_str(w, &["subject"]).unwrap_or_else(|| "(no subject)".into());
                let snippet = pick_str(w, &["snippet"]).unwrap_or_default();
                let reason = pick_str(w, &["reason"]).unwrap_or_default();
                let date_ms = w.get("date_ms").and_then(Value::as_i64).unwrap_or(0);
                let has_draft = w.get("draft").map(|d| !d.is_null()).unwrap_or(false);
                let exp_key = format!("waiting_{thread_id}");
                let expanded = ui_expanded(&exp_key);
                let exp_key_click = exp_key.clone();
                let exp_key_open = exp_key.clone();
                let is_last = i + 1 == total;
                let reply = expanded.then(|| self.draft_reply(&thread_id, w.get("draft"), &from_addr, can_send, window, cx));
                let row = hover_bg(
                    format!("today_waiting_{thread_id}"),
                    p.paper_raised,
                    p.paper_raised.blend(p.overlay_hover),
                    cx,
                    move |el, cx| {
                        let mut el = el
                            .flex()
                            .flex_col()
                            .w_full()
                            .when(!is_last, |d| d.border_b_1().border_color(p.line_soft));
                        let head = div()
                            .id(SharedString::from(format!("today_waiting_head_{exp_key_click}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .px(px(14.))
                            .py(px(10.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                                ui_toggle(&exp_key_click);
                                cx.notify();
                            }))
                            .child(icon_tile(
                                &p,
                                if reason.to_lowercase().contains("asked") {
                                    IconName::MessageCircleQuestionMark
                                } else {
                                    IconName::MessageSquare
                                },
                                if reason.to_lowercase().contains("asked") { Tone::Info } else { Tone::Neutral },
                                false,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.))
                                            .w_full()
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.ink)
                                                    .child(who.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.))
                                                    .text_size(px(13.))
                                                    .text_color(p.ink_soft)
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .child(format!("· {subject}")),
                                            ),
                                    )
                                    .when(!expanded, |d| {
                                        let mut line = reason.clone();
                                        if has_draft {
                                            line.push_str(" · Reply drafted");
                                        }
                                        if !snippet.is_empty() {
                                            if !line.is_empty() {
                                                line.push_str(" · ");
                                            }
                                            line.push_str(&snippet);
                                        }
                                        if line.is_empty() {
                                            d
                                        } else {
                                            d.child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(p.ink_soft)
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .child(line),
                                            )
                                        }
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .flex_none()
                                    .when(has_draft && !expanded, |d| d.child(badge(&p, "Reply drafted", Tone::Success)))
                                    .child(div().text_size(px(11.5)).text_color(p.ink_faint).child(rel_time(date_ms)))
                                    .child(widgets::icon(
                                        if expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                                        p.ink_faint,
                                        14.,
                                    )),
                            );
                        el = el.child(head);
                        if expanded {
                            let mut body = div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .pl(px(58.))
                                .pr(px(14.))
                                .pb(px(14.));
                            if !snippet.is_empty() {
                                body = body.child(
                                    div()
                                        .max_w(px(680.))
                                        .text_size(px(12.5))
                                        .line_height(px(19.))
                                        .text_color(p.ink_soft)
                                        .whitespace_normal()
                                        .child(format!("“{snippet}”")),
                                );
                            }
                            if !reason.is_empty() || has_draft {
                                let line = match (reason.is_empty(), has_draft) {
                                    (false, true) => format!("{reason} · Reply drafted"),
                                    (false, false) => reason.clone(),
                                    (true, true) => "Reply drafted".to_string(),
                                    (true, false) => String::new(),
                                };
                                body = body.child(div().text_size(px(11.5)).text_color(p.ink_muted).child(line));
                            }
                            body = body.children(reply);
                            let dismiss_id = thread_id.clone();
                            body = body.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .child(vbtn(
                                        format!("waiting_open_inbox_{thread_id}"),
                                        None,
                                        "Open in Inbox",
                                        VBtn::Secondary,
                                        false,
                                        &p,
                                        cx,
                                        |this, window, cx| {
                                            clear_hover_state();
                                            this.open_view(View::Inbox, window, cx);
                                        },
                                    ))
                                    .child(vbtn(
                                        format!("waiting_dismiss_{thread_id}"),
                                        Some(IconName::X),
                                        "Doesn't need me",
                                        VBtn::Ghost,
                                        false,
                                        &p,
                                        cx,
                                        move |this, _w, cx| {
                                            clear_hover_state();
                                            this.waiting_dismiss(dismiss_id.clone(), cx);
                                        },
                                    )),
                            );
                            el = el.child(fade_in(body, format!("waiting_exp_{exp_key_open}"), 180, 4.0));
                        }
                        el
                    },
                );
                rows.push(row);
            }
            content = content.child(fade_in_stagger(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .w_full()
                    .pt(px(8.))
                    .child(section_heading(
                        &p,
                        "Waiting on you",
                        (!waiting.is_empty()).then_some(waiting.len()),
                        Some("People whose messages look like they need an answer from you."),
                    ))
                    .child(if rows.is_empty() {
                        let synced = self.today.pointer("/mail/messages").and_then(Value::as_u64).unwrap_or(0) > 0;
                        today_empty_line(
                            &p,
                            if synced { "Nothing in your inbox is waiting on an answer." } else { "Your mail is still syncing to this computer." },
                        )
                        .pb(px(14.))
                        .into_any_element()
                    } else {
                        self.today_list_card(rows)
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .text_size(px(12.5))
                            .text_color(p.ink_soft)
                            .child("Draft replies to new mail that waits on me (up to 5 a day)")
                            .child(widgets::toggle(
                                "today_auto_draft",
                                self.today.get("auto_draft").and_then(Value::as_bool).unwrap_or(false),
                                &p,
                                cx,
                                |this, on, _w, cx| this.today_set_auto_draft(on, cx),
                            )),
                    ),
                "today_tile_waiting",
                5,
                10.0,
            ));
        }

        content = content.child(self.render_home_week(window, cx));
        if let Some(w) = self.render_today_widgets(cx) {
            content = content.child(w);
        }

        self.pages_shell_wide(
            "today_scroll",
            &format!("{greeting}, {name}"),
            &subtitle,
            Some(actions),
            None,
            content.into_any_element(),
            1180.0,
        )
    }

    /// Rounded group card that holds divided list rows (ListGroup).
    fn today_list_card(&self, rows: Vec<AnyElement>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .overflow_hidden()
            .children(rows)
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Inbox
    // -----------------------------------------------------------------------

    #[allow(dead_code)]
    fn refresh_inbox(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api.list_inbox().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::InboxLoaded(r)).await;
        });
    }

    fn inbox_action(&self, path: String, body: Value) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            match api.post(&path, body).await {
                Ok(_) => {
                    let r = api.list_inbox().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::InboxLoaded(r)).await;
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                }
            }
        });
    }

    fn inbox_mark_read(&self, id: String) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let _ = api.patch(&format!("/api/inbox/{id}"), json!({ "read": true })).await;
            let r = api.list_inbox().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::InboxLoaded(r)).await;
        });
    }

    fn inbox_row(&self, item: &Value, last: bool, cx: &mut Context<Root>) -> AnyElement {
        let p = self.palette;
        let id = s(item, "id");
        let title = pick_str(item, &["title"]).unwrap_or_else(|| "Untitled".into());
        let body = pick_str(item, &["body"]).unwrap_or_default();
        let kind = pick_str(item, &["kind"]).unwrap_or_default();
        let read = item.get("read").and_then(Value::as_bool).unwrap_or(false);
        let created = item.get("created_at").and_then(Value::as_i64).unwrap_or(0);
        let pending = item
            .get("pending_action")
            .map(|v| !v.is_null())
            .unwrap_or(false);
        let done = item.get("done_at").map(|v| !v.is_null()).unwrap_or(false);
        let task_id = s(item, "task_id");
        let chat_id = s(item, "chat_id");
        let source = self
            .schedules
            .get("tasks")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|t| !task_id.is_empty() && s(t, "id") == task_id))
            .map(|t| s(t, "title"))
            .filter(|t| !t.is_empty());
        let base_source = source.unwrap_or_else(|| {
            if !chat_id.is_empty() {
                "From a conversation".into()
            } else {
                "From zWork".into()
            }
        });
        let exp_key = format!("inbox_{id}");
        let expanded = ui_expanded(&exp_key);
        let unread = !read && !done;
        let strong = unread || (pending && !done);
        let asks = pending && !done;
        let is_error = kind == "error";
        let (icon, icon_color) = match kind.as_str() {
            "error" => (IconName::TriangleAlert, p.error),
            "question" => (IconName::MessageCircleQuestionMark, p.info),
            _ => (IconName::Sparkles, p.ink),
        };
        let exp_click = exp_key.clone();
        let list_card_bg = p.paper_raised;
        let row_hover = p.paper_raised.blend(p.overlay_hover);

        hover_bg(format!("inbox_row_{id}"), list_card_bg, row_hover, cx, move |el, cx| {
            // Left gutter: unread accent dot (upstream `bg-accent` 6px dot).
            let dot = div()
                .flex()
                .flex_none()
                .justify_center()
                .w(px(6.))
                .pt(px(12.))
                .when(unread, |d| d.child(div().size(px(6.)).rounded_full().bg(p.accent)));

            // 30px round icon: sunken circle with hairline; glyph carries the tone.
            let badge_icon = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(30.))
                .mt(px(1.))
                .rounded_full()
                .border_1()
                .border_color(p.line)
                .bg(p.paper_sunken)
                .child(widgets::icon(icon, icon_color, 16.));

            // Message body: title, source line, clamped text; click toggles expansion.
            let mut clickable = div()
                .id(SharedString::from(format!("inbox_head_{id}")))
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .cursor_pointer()
                .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                    ui_toggle(&exp_click);
                    cx.notify();
                }))
                .child(
                    div()
                        .w_full()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(if strong { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(if strong { p.ink } else { p.ink_soft })
                        .whitespace_normal()
                        .child(title.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .w_full()
                        .when(is_error, |d| {
                            d.child(widgets::icon(IconName::TriangleAlert, p.error, 14.))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .text_color(p.ink_muted)
                                        .child("Didn't finish,"),
                                )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(p.ink_muted)
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(base_source.clone()),
                        ),
                );
            if !body.is_empty() {
                if expanded {
                    clickable = clickable.child(
                        div().mt(px(8.)).max_w(px(620.)).child(fade_in(
                            div()
                                .text_size(px(13.))
                                .line_height(px(21.))
                                .text_color(p.ink_soft)
                                .whitespace_normal()
                                .child(body.clone()),
                            format!("inbox_body_{id}"),
                            180,
                            4.0,
                        )),
                    );
                } else {
                    clickable = clickable.child(
                        div()
                            .mt(px(8.))
                            .max_w(px(620.))
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(p.ink_soft)
                            .line_clamp(2)
                            .child(body.clone()),
                    );
                }
            }

            // Right cluster: quiet row actions + time + chevron.
            let mut right = div().flex().flex_none().flex_row().items_center().gap(px(2.));
            if !asks {
                if done {
                    let k = id.clone();
                    right = right.child(row_icon_btn(
                        format!("inbox_quick_undo_{id}"),
                        IconName::Undo2,
                        &p,
                        cx,
                        move |this, _w, _cx| {
                            hover_reset(&format!("inbox_row_{k}"));
                            this.inbox_action("/api/inbox/done".into(), json!({ "ids": [k.clone()], "done": false }));
                        },
                    ));
                } else {
                    let k = id.clone();
                    right = right.child(row_icon_btn(
                        format!("inbox_quick_done_{id}"),
                        IconName::Check,
                        &p,
                        cx,
                        move |this, _w, _cx| {
                            hover_reset(&format!("inbox_row_{k}"));
                            this.inbox_action("/api/inbox/done".into(), json!({ "ids": [k.clone()], "done": true }));
                        },
                    ));
                }
            }
            right = right.child(
                div()
                    .ml(px(6.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .whitespace_nowrap()
                    .child(rel_time(created)),
            );
            right = right.child(widgets::icon(
                if expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                p.ink_faint,
                14.,
            ));

            let mut col = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .child(div().flex().flex_row().items_start().gap(px(8.)).w_full().child(clickable).child(right));

            // Approval buttons stay visible; the labelled row actions show when expanded.
            if asks || expanded {
                col = col.child(
                    div()
                        .mt(px(12.))
                        .child(inbox_row_actions(&id, pending, done, read, expanded, &p, cx)),
                );
            }

            el.flex()
                .flex_row()
                .items_start()
                .gap(px(12.))
                .w_full()
                .px(px(20.))
                .py(px(16.))
                .when(!last, |d| d.border_b_1().border_color(p.line_soft))
                .child(dot)
                .child(badge_icon)
                .child(col)
        })
    }

    pub(crate) fn render_inbox(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let items = self.inbox.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let unread = self.inbox.get("unread_count").and_then(Value::as_u64).unwrap_or(0);
        let tab = ui_inbox_tab();

        let open_items: Vec<&Value> = items
            .iter()
            .filter(|i| i.get("done_at").map(|v| v.is_null()).unwrap_or(true))
            .collect();
        let done_items: Vec<&Value> = items
            .iter()
            .filter(|i| i.get("done_at").map(|v| !v.is_null()).unwrap_or(false))
            .collect();
        let needs_ok: Vec<&Value> = open_items
            .iter()
            .copied()
            .filter(|i| i.get("pending_action").map(|v| !v.is_null()).unwrap_or(false))
            .collect();
        let waiting_count = needs_ok.len();
        let unread_open = open_items
            .iter()
            .filter(|i| !i.get("read").and_then(Value::as_bool).unwrap_or(false))
            .count();

        let subtitle = if tab == 1 {
            "What you've handled. Move a message back if it needs another look.".to_string()
        } else if waiting_count > 0 {
            if waiting_count == 1 {
                "One step is waiting for your OK.".to_string()
            } else {
                format!("{waiting_count} steps are waiting for your OK.")
            }
        } else if unread_open > 0 || unread > 0 {
            let n = unread_open.max(unread as usize);
            format!("{n} new {} from zWork.", if n == 1 { "message" } else { "messages" })
        } else {
            "What zWork has to tell you: results from scheduled tasks and steps that need your OK.".to_string()
        };

        // Header actions: Mark all read (when unread) + Clear inbox / Clear done
        // (two-step confirm, upstream `useConfirm` stand-in).
        let clear_targets: Vec<String> = if tab == 1 {
            done_items.iter().map(|i| s(i, "id")).filter(|x| !x.is_empty()).collect()
        } else {
            open_items.iter().map(|i| s(i, "id")).filter(|x| !x.is_empty()).collect()
        };
        let show_mark_all = tab == 0 && (unread > 0 || unread_open > 0) && !open_items.is_empty();
        let clear_label = if tab == 1 { "Clear done" } else { "Clear inbox" };
        let actions: Option<AnyElement> = if show_mark_all || !clear_targets.is_empty() {
            let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.));
            if show_mark_all {
                row = row.child(vbtn(
                    "inbox_all_read",
                    Some(IconName::CheckCheck),
                    "Mark all read",
                    VBtn::Secondary,
                    false,
                    &p,
                    cx,
                    |this, _w, _cx| {
                        clear_hover_state();
                        this.inbox_action("/api/inbox/all-read".into(), json!({}));
                    },
                ));
            }
            if !clear_targets.is_empty() {
                if ui_expanded("inbox_clear_confirm") {
                    row = row.child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(p.ink_muted)
                            .child(format!("Clear {} messages?", clear_targets.len())),
                    );
                    let ids = clear_targets.clone();
                    row = row.child(vbtn(
                        "inbox_clear_yes",
                        None,
                        clear_label,
                        VBtn::Danger,
                        false,
                        &p,
                        cx,
                        move |this, _w, cx| {
                            ui_set_expanded("inbox_clear_confirm", false);
                            clear_hover_state();
                            this.inbox_action("/api/inbox/delete".into(), json!({ "ids": ids.clone() }));
                            cx.notify();
                        },
                    ));
                    row = row.child(vbtn(
                        "inbox_clear_cancel",
                        None,
                        "Cancel",
                        VBtn::Ghost,
                        false,
                        &p,
                        cx,
                        |_this, _w, cx| {
                            ui_set_expanded("inbox_clear_confirm", false);
                            cx.notify();
                        },
                    ));
                } else {
                    row = row.child(vbtn(
                        "inbox_clear",
                        Some(IconName::Trash),
                        clear_label,
                        VBtn::Danger,
                        false,
                        &p,
                        cx,
                        |_this, _w, cx| {
                            ui_set_expanded("inbox_clear_confirm", true);
                            cx.notify();
                        },
                    ));
                }
            }
            Some(row.into_any_element())
        } else {
            None
        };

        let toolbar = if !items.is_empty() {
            Some(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .w_full()
                    .child(segmented(
                        "inbox_tab",
                        &[
                            (0u8, "Inbox", Some(open_items.len())),
                            (1u8, "Done", Some(done_items.len())),
                        ],
                        &tab,
                        &p,
                        cx,
                        |_this, v, _w, cx| {
                            ui_set_inbox_tab(v);
                            cx.notify();
                        },
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut content = div().flex().flex_col().w_full().gap(px(24.));

        if items.is_empty() {
            let empty = if self.inbox_loaded {
                self.empty_state(
                    IconName::Inbox,
                    "Nothing new",
                    "When a scheduled task finishes, or zWork needs a decision from you, it writes to you here.",
                    Some(widgets::button(
                        "inbox_empty_schedule",
                        "Schedule a task",
                        BtnKind::Secondary,
                        &p,
                        false,
                        cx,
                        |this, window, cx| {
                            clear_hover_state();
                            this.open_view(View::Scheduled, window, cx);
                        },
                    )),
                )
            } else {
                self.empty_state(IconName::Inbox, "Loading inbox…", "Checking what zWork has for you.", None)
            };
            content = content.child(empty);
        } else if tab == 1 {
            if done_items.is_empty() {
                content = content.child(self.empty_state(
                    IconName::Check,
                    "Nothing done yet",
                    "A message moves here once you approve it, turn it down or mark it done.",
                    None,
                ));
            } else {
                let total = done_items.len();
                let rows: Vec<AnyElement> = done_items
                    .iter()
                    .enumerate()
                    .map(|(i, it)| self.inbox_row(it, i + 1 == total, cx))
                    .collect();
                content = content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .w_full()
                        .child(section_heading(&p, "Done", Some(total), None))
                        .child(self.today_list_card(rows)),
                );
            }
        } else {
            let rest: Vec<&Value> = open_items
                .iter()
                .copied()
                .filter(|i| !i.get("pending_action").map(|v| !v.is_null()).unwrap_or(false))
                .collect();
            if open_items.is_empty() {
                content = content.child(self.empty_state(
                    IconName::CheckCheck,
                    "All caught up",
                    "Everything zWork sent you is handled. It stays under Done if you need it again.",
                    None,
                ));
            } else {
                if !needs_ok.is_empty() {
                    let total = needs_ok.len();
                    let rows: Vec<AnyElement> = needs_ok
                        .iter()
                        .enumerate()
                        .map(|(i, it)| self.inbox_row(it, i + 1 == total, cx))
                        .collect();
                    content = content.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .w_full()
                            .child(section_heading(
                                &p,
                                "Needs your OK",
                                None,
                                Some("zWork stopped before these steps because nobody was there to say yes."),
                            ))
                            .child(self.today_list_card(rows)),
                    );
                }
                let today: Vec<&Value> = rest.iter().copied().filter(|i| is_today_ms(i.get("created_at").and_then(Value::as_i64).unwrap_or(0))).collect();
                let earlier: Vec<&Value> = rest.iter().copied().filter(|i| !is_today_ms(i.get("created_at").and_then(Value::as_i64).unwrap_or(0))).collect();
                for (label, group) in [("Today", today), ("Earlier", earlier)] {
                    if group.is_empty() {
                        continue;
                    }
                    let total = group.len();
                    let rows: Vec<AnyElement> = group
                        .iter()
                        .enumerate()
                        .map(|(i, it)| self.inbox_row(it, i + 1 == total, cx))
                        .collect();
                    content = content.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .w_full()
                            .child(section_heading(&p, label, Some(total), None))
                            .child(self.today_list_card(rows)),
                    );
                }
            }
        }

        self.page_shell_full("inbox_scroll", "Inbox", &subtitle, actions, toolbar, content.into_any_element())
    }

    // -----------------------------------------------------------------------
    // Notes
    // -----------------------------------------------------------------------

    fn load_note(&self, id: &str) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        let id = id.to_string();
        runtime().spawn(async move {
            let result = api.get(&format!("/api/notes/{id}")).await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::NoteLoaded { id, result }).await;
        });
    }

    #[allow(dead_code)]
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

    fn save_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.note_editing.clone() else { return };
        let raw_title = self.note_title_input.read(cx).value().to_string();
        let body = self.note_editor.read(cx).value().to_string();
        let title = raw_title.trim().to_string();
        let title = if title.is_empty() { "Untitled note".to_string() } else { title };
        let saved_title = if raw_title.trim().is_empty() { "Untitled note".to_string() } else { raw_title.clone() };
        VIEW_UI.with(|u| {
            u.borrow_mut().note_snapshot = Some((id.clone(), saved_title, body.clone()));
        });
        self.note_editor.update(cx, |_state, _cx| {});
        let _ = window;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let result = api
                .put(&format!("/api/notes/{id}"), json!({ "title": title, "body": body }))
                .await
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::NoteSaved { result }).await;
        });
        cx.notify();
    }

    fn delete_note(&mut self, id: &str, cx: &mut Context<Self>) {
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
        self.note_title.clear();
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

    /// Editor page: back row (All notes · status · Save · Delete), then the
    /// document card with a borderless title field, metadata row, hairline and
    /// the Markdown body editor.
    fn render_note_editor(&self, id: &str, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // Observe the title/body inputs once so typing re-renders the status line.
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
            cx.observe(&self.note_title_input, |_this, _e, cx| cx.notify()).detach();
            cx.observe(&self.note_editor, |_this, _e, cx| cx.notify()).detach();
        }
        let cur_title = self.note_title_input.read(cx).value().to_string();
        let cur_body = self.note_editor.read(cx).value().to_string();
        // "Unsaved changes" is derived by diffing against the last loaded/saved
        // snapshot (the first render after a load records the baseline).
        let dirty = VIEW_UI.with(|u| {
            let mut b = u.borrow_mut();
            match &b.note_snapshot {
                Some((sid, t, body)) if sid == id => *t != cur_title || *body != cur_body,
                _ => {
                    b.note_snapshot = Some((id.to_string(), cur_title.clone(), cur_body.clone()));
                    false
                }
            }
        });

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

        let back_id = id.to_string();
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
            move |this, window, cx| {
                let t = this.note_title_input.read(cx).value().to_string();
                let body_text = this.note_editor.read(cx).value().to_string();
                let is_dirty = VIEW_UI.with(|u| {
                    let ui = u.borrow();
                    match &ui.note_snapshot {
                        Some((sid, st, sbody)) => sid != &back_id || *st != t || *sbody != body_text,
                        None => false,
                    }
                });
                if is_dirty {
                    this.save_note(window, cx);
                }
                this.note_editing = None;
                this.note_title.clear();
                this.note_pending = None;
                ui_set_expanded("note_del_confirm", false);
                VIEW_UI.with(|u| {
                    u.borrow_mut().note_snapshot = None;
                });
                cx.notify();
            },
        ));
        back_row = back_row.child(div().flex_1());
        back_row = back_row.child(
            div()
                .flex_none()
                .text_size(px(11.5))
                .text_color(if dirty { p.ink_muted } else { p.ink_faint })
                .child(if dirty { "Unsaved changes" } else { "Saved" }),
        );
        back_row = back_row.child(vbtn(
            "note_save",
            None,
            "Save note",
            VBtn::Primary,
            false,
            &p,
            cx,
            |this, window, cx| this.save_note(window, cx),
        ));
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

    // -----------------------------------------------------------------------
    // Scheduled
    // -----------------------------------------------------------------------

    #[allow(dead_code)]
    fn refresh_schedules(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api.list_schedules().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::SchedulesLoaded(r)).await;
        });
    }

    /// Opens the New / Edit scheduled task dialog; `task` None = a blank new one.
    pub fn open_schedule_form(&mut self, task: Option<&Value>, window: &mut Window, cx: &mut Context<Self>) {
        let t = task.cloned().unwrap_or_else(|| json!({}));
        let timing = schedule::timing_from_task(&t);
        let title = s(&t, "title");
        let prompt = s(&t, "prompt");
        self.sched_form = Some(schedule::Form {
            edit_id: task.map(|t| s(t, "id")),
            email: t.get("trigger_type").and_then(Value::as_str) == Some("email"),
            only_changes: t.get("only_when_changed").and_then(Value::as_bool).unwrap_or(false),
            enabled: t.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            error: None,
            busy: false,
            timing: timing.clone(),
        });
        self.schedule_title_input.update(cx, |st, cx| st.set_value(title, window, cx));
        self.schedule_prompt_input.update(cx, |st, cx| {
            st.set_value(prompt, window, cx);
            st.focus(window, cx);
        });
        self.schedule_interval_input.update(cx, |st, cx| st.set_value(timing.amount, window, cx));
        self.schedule_time_input.update(cx, |st, cx| st.set_value(timing.time, window, cx));
        cx.notify();
    }

    fn submit_schedule_form(&mut self, cx: &mut Context<Self>) {
        let Some(mut form) = self.sched_form.clone() else { return };
        if form.busy {
            return;
        }
        let prompt = self.schedule_prompt_input.read(cx).value().trim().to_string();
        let typed = self.schedule_title_input.read(cx).value().trim().to_string();
        form.timing.amount = self.schedule_interval_input.read(cx).value().trim().to_string();
        form.timing.time = self.schedule_time_input.read(cx).value().trim().to_string();
        let fail = |this: &mut Self, msg: String, cx: &mut Context<Self>| {
            if let Some(f) = this.sched_form.as_mut() {
                f.error = Some(msg);
            }
            cx.notify();
        };
        if prompt.is_empty() {
            return fail(self, "Say what zWork should do.".into(), cx);
        }
        let mut body = json!({
            "title": if typed.is_empty() { schedule::name_from(&prompt) } else { typed },
            "prompt": prompt,
            "enabled": form.enabled,
            "only_when_changed": form.only_changes,
        });
        if !form.email {
            match schedule::trigger_fields(&form.timing, form.edit_id.is_some()) {
                Ok(Value::Object(m)) => body.as_object_mut().unwrap().extend(m),
                Ok(_) => {}
                Err(e) => return fail(self, e, cx),
            }
        }
        if let Some(f) = self.sched_form.as_mut() {
            f.busy = true;
            f.error = None;
        }
        let api = self.api.clone();
        let tx = self.tx.clone();
        let edit_id = form.edit_id.clone();
        runtime().spawn(async move {
            let res = match &edit_id {
                Some(id) => api.patch(&format!("/api/schedules/{id}"), body).await,
                None => api.post("/api/schedules", body).await,
            };
            let r = match res {
                Ok(v) => match v.get("error").and_then(Value::as_str) {
                    Some(e) => Err(e.to_string()),
                    None => Ok(if edit_id.is_some() { "Changes saved".to_string() } else { "Scheduled".to_string() }),
                },
                Err(e) => Err(api_error_text(&e)),
            };
            if r.is_ok() {
                let l = api.list_schedules().await.map_err(|e| api_error_text(&e));
                let _ = tx.send(AppEvent::SchedulesLoaded(l)).await;
            }
            let _ = tx.send(AppEvent::ScheduleSaved(r)).await;
        });
        cx.notify();
    }

    pub(crate) fn render_schedule_modal(
        &self,
        pane_left: f32,
        seam: f32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use schedule::Repeat;
        let p = self.palette;
        let Some(form) = self.sched_form.clone() else { return div().into_any_element() };
        let editing = form.edit_id.is_some();
        let mut timing = form.timing.clone();
        timing.amount = self.schedule_interval_input.read(cx).value().trim().to_string();
        timing.time = self.schedule_time_input.read(cx).value().trim().to_string();
        let can_save = !form.busy && !self.schedule_prompt_input.read(cx).value().trim().is_empty();
        let label = |text: &'static str| -> Div {
            div().text_size(px(12.5)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(text)
        };
        let shell = || {
            div().w_full().rounded(px(9.)).border_1().border_color(p.line).bg(p.paper).overflow_hidden()
        };

        let mut body = div().flex().flex_col().gap(px(14.)).w_full().px(px(20.)).pt(px(16.)).pb(px(4.));
        body = body
            .child(div().flex().flex_col().gap(px(7.)).child(label("Task name")).child(
                shell().h(px(38.)).flex().items_center().child(
                    gpui_kit::component::input::Input::new(&self.schedule_title_input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .cleanable(false)
                        .h(px(36.)),
                ),
            ))
            .child(
                div().flex().flex_col().gap(px(7.)).child(label("What should zWork do?")).child(
                    shell().child(
                        gpui_kit::component::input::Textarea::new(&self.schedule_prompt_input)
                            .appearance(false)
                            .bordered(false)
                            .h(px(96.)),
                    ),
                ).child(
                    div().text_size(px(11.5)).text_color(p.ink_faint).child("Each run starts fresh, so say everything it needs to know."),
                ),
            );

        if form.email {
            body = body.child(
                div().text_size(px(12.5)).text_color(p.ink_muted).child("This task runs when matching mail arrives. Only its text and switches can be changed here."),
            );
        } else {
            let mut when = div().flex().flex_col().gap(px(10.)).w_full().child(label("Repeat")).child(segmented(
                "sched_repeat",
                &[
                    (Repeat::Daily, "Every day", None),
                    (Repeat::Weekdays, "Weekdays", None),
                    (Repeat::Days, "Some days", None),
                    (Repeat::Interval, "Every few hours", None),
                ],
                &timing.repeat,
                &p,
                cx,
                |this, v, _w, cx| {
                    if let Some(f) = this.sched_form.as_mut() {
                        f.timing.repeat = v;
                    }
                    cx.notify();
                },
            ));
            if timing.repeat == Repeat::Days {
                let mut days = div().flex().flex_row().flex_wrap().gap(px(4.));
                for (i, name) in schedule::DAY_NAMES.iter().enumerate() {
                    let on = timing.days[i];
                    days = days.child(
                        div()
                            .id(SharedString::from(format!("sched_day_{i}")))
                            .px(px(10.))
                            .py(px(4.))
                            .rounded_full()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .when(on, |d| d.bg(p.ink).text_color(p.paper))
                            .when(!on, |d| d.text_color(p.ink_muted).hover(move |s| s.bg(p.overlay_hover).text_color(p.ink)))
                            .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                                if let Some(f) = this.sched_form.as_mut() {
                                    f.timing.days[i] = !f.timing.days[i];
                                }
                                cx.notify();
                            }))
                            .child(*name),
                    );
                }
                when = when.child(days);
            }
            let line = if timing.repeat == Repeat::Interval {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(13.)).text_color(p.ink).child("Every"))
                    .child(shell().w(px(84.)).h(px(36.)).child(
                        gpui_kit::component::input::Input::new(&self.schedule_interval_input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .cleanable(false)
                            .h(px(34.)),
                    ))
                    .child(segmented(
                        "sched_unit",
                        &[(false, "minutes", None), (true, "hours", None)],
                        &timing.hours,
                        &p,
                        cx,
                        |this, v, _w, cx| {
                            if let Some(f) = this.sched_form.as_mut() {
                                f.timing.hours = v;
                            }
                            cx.notify();
                        },
                    ))
            } else {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(13.)).text_color(p.ink).child("At"))
                    .child(shell().w(px(84.)).h(px(36.)).child(
                        gpui_kit::component::input::Input::new(&self.schedule_time_input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .cleanable(false)
                            .h(px(34.)),
                    ))
                    .child(div().text_size(px(11.5)).text_color(p.ink_faint).child("24-hour clock, like 09:00 or 14:30"))
            };
            body = body.child(when.child(line));
        }

        let switch_row = |text: &'static str, on: bool, key: &'static str, cx: &mut Context<Root>, f: fn(&mut schedule::Form, bool)| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .w_full()
                .child(div().text_size(px(13.)).text_color(p.ink).child(text))
                .child(widgets::toggle(key, on, &p, cx, move |this, v, _w, cx| {
                    if let Some(form) = this.sched_form.as_mut() {
                        f(form, v);
                    }
                    cx.notify();
                }))
        };
        body = body.child(switch_row("Only tell me when something changed", form.only_changes, "sched_only_changes", cx, |f, v| f.only_changes = v));
        if editing {
            body = body.child(switch_row(if form.enabled { "Runs on schedule" } else { "Paused" }, form.enabled, "sched_enabled", cx, |f, v| f.enabled = v));
        }
        let (hint, hint_color) = match (&form.error, schedule::trigger_fields(&timing, false)) {
            (Some(e), _) => (e.clone(), p.error),
            (None, Err(e)) if !form.email => (e, p.error),
            _ => {
                let when = if form.email { "When matching mail arrives".to_string() } else { schedule::describe(&timing) };
                (
                    format!("{when}, while zWork is open and your computer is awake. {}", if form.only_changes { "You hear from it in your Inbox only when something changed." } else { "Results go to your Inbox." }),
                    p.ink_faint,
                )
            }
        };
        body = body.child(div().text_size(px(11.5)).line_height(px(17.)).text_color(hint_color).whitespace_normal().child(hint));

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .px(px(20.))
            .pt(px(18.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .child(if editing { "Edit scheduled task" } else { "New scheduled task" }),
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
            .child(vbtn("sched_modal_cancel", None, "Cancel", VBtn::Secondary, form.busy, &p, cx, |this, _w, cx| {
                this.close_schedule_form(cx);
            }))
            .child(vbtn(
                "sched_modal_save",
                None,
                if form.busy { "Saving…" } else if editing { "Save changes" } else { "Schedule it" },
                VBtn::Primary,
                !can_save,
                &p,
                cx,
                |this, _w, cx| this.submit_schedule_form(cx),
            ));
        dialog_overlay("sched_modal", 540., pane_left, seam, header, body, footer, &p, cx, |this, cx| this.close_schedule_form(cx))
    }

    /// Closes the scheduled task dialog, unless it is busy saving.
    pub(crate) fn close_schedule_form(&mut self, cx: &mut Context<Self>) {
        if self.sched_form.as_ref().is_some_and(|f| !f.busy) {
            self.sched_form = None;
            cx.notify();
        }
    }

    /// The keyboard shortcuts window (`KeybindingsModal` in React).
    pub(crate) fn render_shortcuts_modal(&self, pane_left: f32, seam: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let header = div()
            .px(px(20.))
            .pt(px(18.))
            .pb(px(12.))
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.ink)
            .child("Keyboard shortcuts");
        let body = div().px(px(20.)).child(crate::ui::settings::shortcut_list(&p));
        let footer = div().flex().justify_end().px(px(20.)).pt(px(14.)).pb(px(18.)).child(vbtn(
            "shortcuts_close",
            None,
            "Close",
            VBtn::Secondary,
            false,
            &p,
            cx,
            |this, _w, cx| {
                this.shortcuts_open = false;
                cx.notify();
            },
        ));
        dialog_overlay("shortcuts_modal", 540., pane_left, seam, header, body, footer, &p, cx, |this, cx| {
            this.shortcuts_open = false;
            cx.notify();
        })
    }

    fn schedule_action(&self, path: String, method: &'static str, body: Option<Value>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let res = match method {
                "POST" => api.post(&path, body.unwrap_or(json!({}))).await,
                "PATCH" => api.patch(&path, body.unwrap_or(json!({}))).await,
                "DELETE" => api.delete(&path).await,
                _ => Ok(Value::Null),
            };
            match res {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(Value::as_str) {
                        let _ = tx.send(AppEvent::Toast(err.to_string())).await;
                    }
                    let r = api.list_schedules().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::SchedulesLoaded(r)).await;
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                }
            }
        });
    }

    fn schedule_row(&self, t: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(t, "id");
        let title = pick_str(t, &["title"]).unwrap_or_else(|| "Scheduled task".into());
        let prompt = pick_str(t, &["prompt"]).unwrap_or_default();
        let enabled = t.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let running = t.get("running").and_then(Value::as_bool).unwrap_or(false);
        let summary = schedule_summary(t);
        let next_run = t.get("next_run_at").and_then(Value::as_i64).unwrap_or(0);
        let last_run = t.get("last_run_at").and_then(Value::as_i64).unwrap_or(0);
        let last_chat = s(t, "last_chat_id");
        let is_interval = t.get("interval_minutes").and_then(Value::as_u64).is_some();
        let meta = if enabled {
            if running {
                format!("{summary} · running now")
            } else if next_run > 0 {
                format!("{summary} · next {}", future_time(next_run))
            } else {
                summary.clone()
            }
        } else {
            format!("Paused · {summary}")
        };
        let exp_key = format!("sched_{id}");
        let expanded = ui_expanded(&exp_key);
        let k_head = exp_key.clone();
        let k_toggle = id.clone();
        let k_run = id.clone();
        let k_quick = id.clone();
        let k_chat = last_chat.clone();
        let k_del = id.clone();
        let task_edit = t.clone();
        let edit_key = format!("sched_edit_{id}");
        let k_exp_render = exp_key.clone();
        let list_card_bg = p.paper_raised;
        let row_hover = p.paper_raised.blend(p.overlay_hover);

        hover_bg(format!("sched_row_{id}"), list_card_bg, row_hover, cx, move |el, cx| {
            let mut el = el.flex().flex_col().w_full();
            let head = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .w_full()
                .px(px(14.))
                .py(px(10.))
                .child(icon_tile(
                    &p,
                    if is_interval { IconName::Repeat } else { IconName::CalendarDays },
                    if running { Tone::Info } else { Tone::Neutral },
                    false,
                ))
                .child(
                    div()
                        .id(SharedString::from(format!("sched_head_{k_head}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .flex_1()
                        .min_w(px(0.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                            ui_toggle(&k_head);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(if enabled { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(if enabled { p.ink } else { p.ink_muted })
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
                                ),
                        )
                        .child(widgets::icon(
                            if expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                            p.ink_faint,
                            14.,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .flex_none()
                        .child(row_icon_btn(edit_key, IconName::Pencil, &p, cx, move |this, window, cx| {
                            this.open_schedule_form(Some(&task_edit), window, cx);
                        }))
                        .when(running, |d| d.child(badge(&p, "Running", Tone::Info)))
                        .when(!running, |d| {
                            d.child(row_icon_btn(
                                format!("sched_quick_run_{k_quick}"),
                                IconName::Play,
                                &p,
                                cx,
                                move |this, _w, _cx| {
                                    this.schedule_action(
                                        format!("/api/schedules/{}/run", k_quick.clone()),
                                        "POST",
                                        Some(json!({})),
                                    );
                                },
                            ))
                        })
                        .child(widgets::toggle(
                            format!("sched_toggle_{k_toggle}"),
                            enabled,
                            &p,
                            cx,
                            move |this, on, _w, _cx| {
                                this.schedule_action(
                                    format!("/api/schedules/{}", k_toggle.clone()),
                                    "PATCH",
                                    Some(json!({ "enabled": on })),
                                );
                            },
                        )),
                );
            el = el.child(head);
            if expanded {
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .pl(px(58.))
                    .pr(px(14.))
                    .pb(px(14.));
                if !prompt.is_empty() {
                    body = body.child(
                        div()
                            .max_w(px(620.))
                            .text_size(px(13.))
                            .line_height(px(21.))
                            .text_color(p.ink_soft)
                            .whitespace_normal()
                            .child(prompt.clone()),
                    );
                }
                let run_line = if last_run > 0 {
                    format!("Last ran {}", rel_time(last_run))
                } else {
                    "Hasn't run yet".to_string()
                };
                let run_line = if running {
                    format!("{run_line} · running now, the result will show up in your Inbox")
                } else {
                    run_line
                };
                body = body.child(div().text_size(px(12.)).text_color(p.ink_faint).child(run_line));
                let mut actions = div().flex().flex_row().flex_wrap().items_center().gap(px(8.));
                if !k_chat.is_empty() {
                    let chat_id = k_chat.clone();
                    actions = actions.child(vbtn(
                        format!("sched_last_result_{id}"),
                        Some(IconName::ArrowRight),
                        "See last result",
                        VBtn::Primary,
                        false,
                        &p,
                        cx,
                        move |this, window, cx| {
                            clear_hover_state();
                            this.open_chat(&chat_id, window, cx);
                        },
                    ));
                }
                actions = actions.child(vbtn(
                    format!("sched_run_{k_run}"),
                    Some(IconName::Play),
                    "Run now",
                    VBtn::Secondary,
                    running,
                    &p,
                    cx,
                    move |this, _w, _cx| {
                        this.schedule_action(format!("/api/schedules/{}/run", k_run.clone()), "POST", Some(json!({})));
                    },
                ));
                let del_controls = confirm_delete_button(
                    format!("sched_del_{k_del}"),
                    format!("sched_del_confirm_{k_del}"),
                    "Delete",
                    &p,
                    cx,
                    move |this, _w, _cx| {
                        hover_reset(&format!("sched_row_{k_del}"));
                        this.schedule_action(format!("/api/schedules/{}", k_del.clone()), "DELETE", None);
                    },
                );
                actions = actions.children(del_controls);
                body = body.child(actions);
                el = el.child(fade_in(body, format!("sched_exp_{k_exp_render}"), 180, 4.0));
            }
            el
        })
    }

    pub(crate) fn render_scheduled(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let active_count = tasks
            .iter()
            .filter(|t| t.get("enabled").and_then(Value::as_bool).unwrap_or(true))
            .count();
        let paused_count = tasks.len().saturating_sub(active_count);

        let subtitle = if tasks.is_empty() {
            "Work zWork does on its own, on a schedule. What it finds lands in your Inbox.".to_string()
        } else if active_count == 0 {
            "Everything is paused. Turn a task on to let zWork run it again.".to_string()
        } else {
            format!("{active_count} running on a schedule. What they find lands in your Inbox.")
        };

        let filter = ui_sched_filter();
        let show_filter = tasks.len() >= 4 && active_count > 0 && paused_count > 0;
        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(self.week_switch(cx))
            .when(show_filter && !week::week_shown(), |d| {
                d.child(segmented(
                        "sched_filter",
                        &[
                            (0u8, "All", Some(tasks.len())),
                            (1u8, "On", Some(active_count)),
                            (2u8, "Paused", Some(paused_count)),
                        ],
                        &filter,
                        &p,
                        cx,
                        |_this, v, _w, cx| {
                            ui_set_sched_filter(v);
                            cx.notify();
                        },
                    ))
            });

        let new_btn = |key: &'static str, cx: &mut Context<Root>| -> AnyElement {
            vbtn(key, Some(IconName::Plus), "New task", VBtn::Primary, false, &p, cx, |this, window, cx| {
                this.open_schedule_form(None, window, cx);
            })
        };
        let actions = new_btn("schedule_new", cx);

        let mut content = div().flex().flex_col().w_full().gap(px(24.));

        if week::week_shown() {
            content = content.child(self.render_week(false, 960., window, cx));
        } else if tasks.is_empty() {
            let empty = if self.schedules_loaded {
                self.empty_state(
                    IconName::CalendarClock,
                    "No scheduled tasks yet",
                    "Create a recurring task. Results land in your Inbox so you can approve what needs a decision.",
                    Some(new_btn("schedule_empty_new", cx)),
                )
            } else {
                self.empty_state(IconName::CalendarClock, "Loading scheduled tasks…", "Checking what runs on a schedule.", None)
            };
            content = content.child(empty);
        } else {
            let visible: Vec<&Value> = tasks
                .iter()
                .filter(|t| {
                    let enabled = t.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                    match filter {
                        1 if show_filter => enabled,
                        2 if show_filter => !enabled,
                        _ => true,
                    }
                })
                .collect();
            if visible.is_empty() {
                content = content.child(div().w_full().py(px(24.)).flex().justify_center().child(
                    div().text_size(px(13.)).text_color(p.ink_muted).child("No tasks match this filter."),
                ));
            } else {
                let rows: Vec<AnyElement> = visible.iter().map(|t| self.schedule_row(t, cx)).collect();
                content = content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .w_full()
                        .child(section_heading(&p, "Your tasks", Some(tasks.len()), Some("Click a task to see its instructions and actions.")))
                        .child(self.today_list_card(rows)),
                );
            }
        }

        self.page_shell_full(
            "scheduled_scroll",
            "Scheduled",
            &subtitle,
            Some(actions),
            Some(toolbar.into_any_element()),
            content.into_any_element(),
        )
    }

    // -----------------------------------------------------------------------
    // Projects
    // -----------------------------------------------------------------------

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
                .max_w(px(530.))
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
                        .text_color(p.ink_faint)
                        .child("No instructions yet"),
                );
            }
            if !folder.is_empty() {
                el = el.child(
                    div()
                        .w_full()
                        .text_size(px(10.5))
                        .font_family("Consolas")
                        .text_color(p.ink_faint)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(friendly_path(&folder)),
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
                    .text_color(p.ink_faint)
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

        let toolbar = if projects.is_empty() {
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
                let k = id.clone();
                d.child(div().flex().flex_row().gap(px(8.)).mr_auto().children(confirm_delete_button(
                    "project_modal_del".to_string(),
                    format!("project_del_confirm_{id}"),
                    "Delete project",
                    &p,
                    cx,
                    move |this, _w, cx| this.delete_project(k.clone(), cx),
                )))
            })
            .child(cancel)
            .child(create);

        dialog_overlay("project_modal", 460., pane_left, seam, header, body, footer, &p, cx, |this, cx| this.close_new_project(cx))
    }
}

/// A centered dialog over a dimmed window; clicking the dim area closes it.
#[allow(clippy::too_many_arguments)]
fn dialog_overlay(
    id: &'static str,
    width: f32,
    pane_left: f32,
    seam: f32,
    header: impl IntoElement,
    body: impl IntoElement,
    footer: impl IntoElement,
    p: &Palette,
    cx: &mut Context<Root>,
    on_close: impl Fn(&mut Root, &mut Context<Root>) + 'static,
) -> AnyElement {
    let backdrop = div()
        .id(SharedString::from(format!("{id}_backdrop")))
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .bg(rgba(0x000000).opacity(0.42))
        .occlude()
        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _ev: &MouseDownEvent, _w, cx| on_close(this, cx)));
    let card = div()
        .relative()
        .w(px(width))
        .max_h(px(640.))
        .min_h(px(0.))
        .flex()
        .flex_col()
        .rounded(px(16.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_raised)
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), shadow_hsla(p, 0.10)).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(16.), shadow_hsla(p, 0.30)).blur_radius(px(44.)).spread_radius(px(-8.)),
        ])
        .overflow_hidden()
        .occlude()
        .child(div().flex_none().w_full().child(header))
        // The form can outgrow the dialog or a short window: it scrolls, header and buttons stay.
        .child(div().id(SharedString::from(format!("{id}_body"))).w_full().min_h(px(0.)).overflow_y_scroll().child(body))
        .child(div().flex_none().w_full().child(footer))
        .with_animation(
            SharedString::from(format!("{id}_card_in")),
            Animation::new(Duration::from_millis(180)).with_easing(ease_smooth),
            |d: Div, t| d.opacity(t).relative().top(px(8.0 * (1.0 - t))),
        );
    div()
        .id(SharedString::from(format!("{id}_overlay")))
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .occlude()
        .child(backdrop)
        .child(
            // Centered over the main pane, so an open sidebar doesn't pull it off the page's center line.
            div()
                .absolute()
                .top(px(seam))
                .left(px(pane_left))
                .right(px(seam))
                .bottom(px(seam))
                .py(px(16.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(card),
        )
        .into_any_element()
}

fn with_alpha_local(c: Rgba, alpha: f32) -> Hsla {
    let mut h: Hsla = c.into();
    h.a = alpha.clamp(0.0, 1.0);
    h
}

fn shadow_hsla(p: &Palette, alpha: f32) -> Hsla {
    let mut c: Hsla = p.shadow.into();
    c.a = (alpha * if p.is_dark { 2.0 } else { 1.0 }).clamp(0.0, 1.0);
    c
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

// ---------------------------------------------------------------------------
// Free helpers
// ---------------------------------------------------------------------------

fn inbox_delete_controls(id: &str, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
    let del_id = id.to_string();
    let controls = confirm_delete_button(
        format!("inbox_del_{del_id}"),
        format!("inbox_del_confirm_{del_id}"),
        "Delete",
        p,
        cx,
        move |this, _w, _cx| {
            hover_reset(&format!("inbox_row_{del_id}"));
            this.inbox_action("/api/inbox/delete".into(), json!({ "ids": [del_id.clone()] }));
        },
    );
    div().flex().flex_row().items_center().gap(px(6.)).children(controls).into_any_element()
}

/// Action buttons for one inbox message. Pending approvals always show their
/// Approve / skip pair; Done and Inbox rows reveal the rest when expanded.
fn inbox_row_actions(id: &str, pending: bool, done: bool, read: bool, expanded: bool, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
    let mut actions = div().flex().flex_row().flex_wrap().items_center().gap(px(8.));
    if pending && !done {
        let k = id.to_string();
        actions = actions.child(widgets::button(
            format!("inbox_approve_{id}"),
            "Approve",
            BtnKind::Primary,
            p,
            false,
            cx,
            move |this, _w, _cx| {
                hover_reset(&format!("inbox_row_{k}"));
                this.inbox_action(format!("/api/inbox/{}/approve", k.clone()), json!({}));
            },
        ));
        let k = id.to_string();
        actions = actions.child(widgets::button(
            format!("inbox_skip_{id}"),
            "Don't do this",
            BtnKind::Secondary,
            p,
            false,
            cx,
            move |this, _w, _cx| {
                hover_reset(&format!("inbox_row_{k}"));
                this.inbox_action("/api/inbox/done".into(), json!({ "ids": [k.clone()], "done": true }));
            },
        ));
        if expanded {
            actions = actions.child(inbox_delete_controls(id, p, cx));
        }
        return actions.into_any_element();
    }
    if done {
        let k = id.to_string();
        actions = actions.child(widgets::button(
            format!("inbox_back_{id}"),
            "Move back to Inbox",
            BtnKind::Secondary,
            p,
            false,
            cx,
            move |this, _w, _cx| {
                hover_reset(&format!("inbox_row_{k}"));
                this.inbox_action("/api/inbox/done".into(), json!({ "ids": [k.clone()], "done": false }));
            },
        ));
        actions = actions.child(inbox_delete_controls(id, p, cx));
        return actions.into_any_element();
    }
    if !read {
        let k = id.to_string();
        actions = actions.child(widgets::button(
            format!("inbox_read_{id}"),
            "Mark read",
            BtnKind::Secondary,
            p,
            false,
            cx,
            move |this, _w, _cx| {
                hover_reset(&format!("inbox_row_{k}"));
                this.inbox_mark_read(k.clone());
            },
        ));
    }
    let k = id.to_string();
    actions = actions.child(widgets::button(
        format!("inbox_done_{id}"),
        "Done",
        BtnKind::Secondary,
        p,
        false,
        cx,
        move |this, _w, _cx| {
            hover_reset(&format!("inbox_row_{k}"));
            this.inbox_action("/api/inbox/done".into(), json!({ "ids": [k.clone()], "done": true }));
        },
    ));
    actions.child(inbox_delete_controls(id, p, cx)).into_any_element()
}

/// Header strip of a Home bento tile: 12.5px semibold title + optional muted
/// meta on a fixed 40px row.
fn today_tile_head(p: &Palette, title: &str, meta: Option<String>) -> Div {
    let mut head = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_none()
        .h(px(40.))
        .px(px(14.))
        .w_full()
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child(title.to_string()),
        );
    if let Some(meta) = meta.filter(|m| !m.is_empty()) {
        head = head.child(div().text_size(px(12.)).text_color(p.ink_soft).child(meta));
    }
    head
}

/// One quiet line inside a Home tile when that section has nothing to show.
fn today_empty_line(p: &Palette, text: &str) -> Div {
    div()
        .px(px(14.))
        .pt(px(10.))
        .pb(px(14.))
        .text_size(px(12.5))
        .line_height(px(19.))
        .text_color(p.ink_soft)
        .child(text.to_string())
}

fn pick_str(v: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(Value::as_str) {
            if !s.trim().is_empty() {
                return Some(s.trim().to_string());
            }
        }
    }
    None
}

/// "in 2h" / "in 5m" from an epoch-ms timestamp, else the clock time.
fn future_time(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let ms = if ms > 10_000_000_000 { ms } else { ms * 1000 };
    let now = chrono::Utc::now().timestamp_millis();
    let diff = ms - now;
    if diff <= 0 {
        return "soon".into();
    }
    let mins = diff / 60_000;
    if mins < 1 {
        "in under a minute".into()
    } else if mins < 60 {
        format!("in {mins}m")
    } else if mins < 1440 {
        let h = mins / 60;
        let m = mins % 60;
        if m == 0 {
            format!("in {h}h")
        } else {
            format!("in {h}h {m}m")
        }
    } else {
        format!("in {}d", mins / 1440)
    }
}

fn friendly_path(path: &str) -> String {
    let trimmed = path.trim();
    for prefix in ["/Users/", "/home/"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            if let Some((_, tail)) = rest.split_once('/') {
                return tail.to_string();
            }
        }
    }
    if let Some(rest) = trimmed.strip_prefix("C:\\Users\\").or_else(|| trimmed.strip_prefix("c:\\users\\")) {
        if let Some((_, tail)) = rest.split_once('\\') {
            return tail.replace('\\', "/");
        }
    }
    trimmed.to_string()
}

fn schedule_summary(t: &Value) -> String {
    if let Some(m) = t.get("interval_minutes").and_then(Value::as_u64) {
        if m >= 1440 && m % 1440 == 0 {
            let d = m / 1440;
            return if d == 1 { "Every day".into() } else { format!("Every {d} days") };
        }
        if m >= 60 && m % 60 == 0 {
            let h = m / 60;
            return if h == 1 { "Every hour".into() } else { format!("Every {h} hours") };
        }
        return format!("Every {m} minutes");
    }
    if let Some(time) = t.get("daily_time").and_then(Value::as_str) {
        let days = t.get("daily_weekdays").and_then(Value::as_array).map(|a| a.len()).unwrap_or(7);
        if days >= 7 {
            return format!("Every day at {time}");
        }
        // Backend weekday numbers follow `num_days_from_sunday` (0 = Sunday).
        let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        let mut picked: Vec<usize> = t
            .get("daily_weekdays")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|d| d.as_u64()).map(|d| (d as usize) % 7).collect())
            .unwrap_or_default();
        picked.sort_by_key(|d| (d + 6) % 7);
        picked.dedup();
        if picked.is_empty() {
            return format!("{days} days a week at {time}");
        }
        let labels: Vec<&str> = picked.iter().map(|d| names[*d]).collect();
        return format!("{} at {time}", labels.join(", "));
    }
    if t.get("trigger_type").and_then(Value::as_str) == Some("email") {
        return "When matching mail arrives".into();
    }
    "Manual".into()
}
