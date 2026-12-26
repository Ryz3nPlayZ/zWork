//! Secondary pages: Today, Inbox, Notes, Scheduled tasks, Projects.
//!
//! Shared page language follows the original `Page.tsx`: a 960px centered shell
//! with a 22px title + 13px subtitle, a header action row, 16px cards, list
//! rows inside one rounded group, dashed empty states, and quiet motion
//! (180ms page fade, 140ms hover color transitions, eased expands).

use crate::clock::clock;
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
use crate::ui::page;
use crate::ui::sidebar::rel_time;
use crate::ui::widgets::{self, BtnKind};

pub(crate) mod crew;
pub(crate) mod crew_extras;
mod crew_stage;
mod finance;
mod genui_view;
mod home;
pub(crate) mod inbox;
pub(crate) mod group;
mod mail;
mod meetings;
pub(crate) mod mention;
pub(crate) mod project_extras;
pub(crate) mod group_bubbles;
pub(crate) mod lightbox;
mod projects;
mod scheduled;
mod dashboard;
mod today_widgets;
pub(crate) mod week;

use scheduled::schedule_summary;

pub(crate) use finance::finance_visible;
pub(crate) use mail::MAIL_VISIBLE;
pub(crate) mod notes;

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

/// React's `animate-typing`: a soft breath, opacity .3 → 1 at 40% → .3, every 1.2s, eased in
/// and out. For the recording light and a busy recording's icon.
pub(crate) fn breathe<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>) -> impl IntoElement {
    let ease = |x: f32| x * x * (3. - 2. * x);
    // A slow breath needs few frames; capped so a long meeting doesn't keep the window busy.
    el.with_animation(id, Animation::new(Duration::from_millis(1200)).repeat().with_easing(|t| t).with_max_fps(15.0), move |el, t| {
        let up = if t < 0.4 { ease(t / 0.4) } else { 1. - ease((t - 0.4) / 0.6) };
        el.opacity(0.3 + 0.7 * up)
    })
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
    icon_tile_with(p, icon, tone, large, None)
}

/// [`icon_tile`] whose icon breathes (keyed by `breath`) while something works.
pub(crate) fn icon_tile_with(p: &Palette, icon: IconName, tone: Tone, large: bool, breath: Option<SharedString>) -> AnyElement {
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
        .child(match breath {
            Some(id) => breathe(div().child(widgets::icon(icon, fg, isize)), id).into_any_element(),
            None => widgets::icon(icon, fg, isize).into_any_element(),
        })
        .into_any_element()
}

/// A small label for a state. The words carry it, so the tone changes nothing here.
pub(crate) fn badge(p: &Palette, label: &str, _tone: Tone) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(20.))
        .px(px(7.))
        .rounded(px(6.))
        .bg(p.overlay_selected)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink)
        .child(label.to_string())
        .into_any_element()
}

/// Section heading: 13px semibold ink + count in ink-faint, optional one-line description.
/// Old: new code uses `page::section`.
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
            .role(Role::RadioButton)
            .aria_label(*label)
            .aria_selected(active)
            .tab_index(0)
            .focus_visible({
                let ring = page::focus_ring(p);
                move |s| s.shadow(ring)
            })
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
                    .text_color(p.ink_soft)
                    .child(c.to_string()),
            );
        }
        row = row.child(item);
    }
    row.into_any_element()
}

/// Two-step destructive button: "Delete" asks once more inline before running.
/// Old: new code uses `page::danger_item` and `Root::ask`.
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
/// Old: new code uses `page::danger_item` and `Root::ask`.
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
                    if page::too_soon() {
                        return;
                    }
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
            page::just_asked();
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
/// Old: new code uses `page::button`.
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
    /// Whether the note title/body inputs have been observed (once) so typing
    /// saves the note.
    note_observed: bool,
}

thread_local! {
    static VIEW_UI: RefCell<ViewUi> = RefCell::new(ViewUi::default());
}

pub(crate) fn ui_expanded(key: &str) -> bool {
    VIEW_UI.with(|u| u.borrow().expanded.get(key).copied().unwrap_or(false))
}

/// Whether the user opened or closed this; None when they did neither.
fn ui_opened(key: &str) -> Option<bool> {
    VIEW_UI.with(|u| u.borrow().expanded.get(key).copied())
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

fn time_of_ms(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let ms = if ms > 10_000_000_000 { ms } else { ms * 1000 };
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| clock(d.with_timezone(&chrono::Local).time()))
        .unwrap_or_default()
}

/// "today", "tomorrow", "yesterday", else "Fri, Dec 25".
fn day_word(ms: i64) -> String {
    use chrono::Datelike;
    let Some(d) = chrono::DateTime::from_timestamp_millis(ms) else { return String::new() };
    let d = d.with_timezone(&chrono::Local).date_naive();
    match d.num_days_from_ce() - chrono::Local::now().date_naive().num_days_from_ce() {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        _ => d.format("%a, %b %-d").to_string(),
    }
}

fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// "Sat, Dec 20, 2:30 PM" for a meeting reference's start (empty if unparseable).
fn meeting_label(m: &Value) -> String {
    let start = s(m, "start");
    parse_meeting_dt(&start)
        .map(|d| format!("{}, {}", d.format("%a, %b %-d"), clock(d.time())))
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
    /// Old: new code uses `page::page_shell`.
    pub(crate) fn page_shell_full(
        &self,
        scroll_id: &'static str,
        title: &str,
        subtitle: &str,
        actions: Option<AnyElement>,
        toolbar: Option<AnyElement>,
        content: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut shell = page::page_shell(scroll_id, title.to_string(), subtitle.to_string());
        if let Some(actions) = actions {
            shell = shell.action(div().flex_none().child(actions).into_any_element());
        }
        let body = div().flex().flex_col().gap(px(16.)).w_full().children(toolbar).child(content);
        shell.body(self, body, window, cx)
    }

    /// Dashed EmptyState: icon tile, 13.5px semibold sentence, short body, optional action.
    fn empty_state(&self, icon: IconName, title: &str, body: &str, action: Option<AnyElement>) -> AnyElement {
        self.empty_state_with(icon_tile(&self.palette, icon, Tone::Neutral, true), title, body, action)
    }

    /// React's page-level `EmptyState`: it fills the room under the page's header instead of
    /// sitting as a short box over blank space.
    pub(crate) fn page_empty(&self, icon: IconName, title: &str, body: &str, action: Option<AnyElement>) -> AnyElement {
        self.fill_page(self.empty_state(icon, title, body, action))
    }

    /// Grows into the page's free room (the page column is at least the window's height).
    pub(crate) fn fill_page(&self, el: AnyElement) -> AnyElement {
        div().flex().flex_col().flex_1().child(el).into_any_element()
    }

    /// The same, with any tile at the top (Inbox's zWork mark).
    fn empty_state_with(&self, tile: AnyElement, title: &str, body: &str, action: Option<AnyElement>) -> AnyElement {
        let p = self.palette;
        div()
            .flex_1()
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
            .child(tile)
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

    /// The keyboard shortcuts window (`KeybindingsModal` in React).
    pub(crate) fn render_shortcuts_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let close = page::act(|this, _, cx| {
            this.shortcuts_open = false;
            cx.notify();
        });
        let d = page::Dialog { id: "shortcuts", title: "Keyboard shortcuts".into(), width: 480., scrim_closes: true, close: close.clone(), field: None };
        self.dialog(d, div().pt(px(8.)).child(crate::ui::settings::shortcut_list(&p)), window, cx, |first, window, cx| {
            vec![page::button("shortcuts_close", "Close", page::Kind::Secondary).focus(first).on(&p, window, cx, move |this, w, cx| close(this, w, cx))]
        })
    }
}

/// A centered dialog over a dimmed window; clicking the dim area closes it.
#[allow(clippy::too_many_arguments)]
/// Old: new code uses `Root::dialog`.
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
        .bg(black().opacity(0.42))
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
        // A line over the buttons, so a body that scrolls under them reads as scrolling, not cut off.
        .child(div().flex_none().w_full().border_t_1().border_color(p.line_soft).child(footer))
        .with_animation(
            SharedString::from(format!("{id}_card_in")),
            Animation::new(Duration::from_millis(180)).with_easing(ease_smooth),
            |d: Div, t| d.relative().top(px(2.0 * (1.0 - t))),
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
        // The dim and the card fade in together (React's `animate-fade-in` on the overlay).
        .with_animation(SharedString::from(format!("{id}_fade")), Animation::new(Duration::from_millis(180)).with_easing(ease_smooth), |d, t| d.opacity(t))
        .into_any_element()
}

fn shadow_hsla(p: &Palette, alpha: f32) -> Hsla {
    let mut c: Hsla = p.shadow.into();
    c.a = (alpha * if p.is_dark { 2.0 } else { 1.0 }).clamp(0.0, 1.0);
    c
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
