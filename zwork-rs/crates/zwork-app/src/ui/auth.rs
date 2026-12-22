//! Login and onboarding gates, rebuilt 1:1 from LoginScreen.tsx / Onboarding.tsx.
//!
//! Animations:
//! - Ambience: canvas-painted light rays from the left with a slow sine pulse (repeating `with_animation`).
//! - Rotating headline word: one 15s repeating `with_animation`; 5 words x 3s, each change is a
//!   500ms slide-up + fade (cubic-bezier(0.25, 0.1, 0.25, 1)), exit then enter like AnimatePresence.
//! - Card / body entrances: oneshot `with_animation` (fade + slide, house curve 0.22, 1, 0.36, 1).
//! - Hover / press: `gpui_base::motion::transition` drives CSS-like value transitions (colors for
//!   hover, a press amount that shrinks buttons to ~0.97 scale) without adding fields to `Root`.
//!   Pointer hover / press ids live in UI-thread thread-locals in this module.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::base::motion::{self, Transition as MotionTransition};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{LoginMode, Root};
use crate::theme::Palette;
use crate::ui::widgets;

// ───────────────────────────── constants ─────────────────────────────

const ROTATING_WORDS: [&str; 5] = [
    "weekly paperwork",
    "expense reports",
    "unpaid invoices",
    "client updates",
    "monthly reports",
];
const WORD_MS: f32 = 3000.0;
const WORD_FADE_MS: f32 = 500.0;
/// The word roller is 1.18em tall at the lg headline size (h-[1.18em]).
const WORD_BOX_EM: f32 = 1.18;

const JOB_QUESTION: &str = "What do you do every week that you'd rather hand off?";
/// What each choice puts in the message box, as in the React app (`lib/chores.ts`).
const JOBS: [(&str, &str); 6] = [
    (
        "Monthly expense report",
        "Set up my monthly expense report. Ask me which bank or card export to use and what the report should look like, make it once as an Excel file so I can check it, then offer to repeat it every month.",
    ),
    (
        "Morning inbox summary",
        "Summarize my inbox each morning: what needs a reply, what can wait, and any dates or deadlines. Ask me which email account to use, do it once so I can check it, then offer to repeat it every weekday.",
    ),
    (
        "Chase unpaid invoices",
        "Help me chase unpaid invoices. Ask me where my list of invoices is, draft a polite reminder for each overdue one, and show me before anything is sent. Then offer to repeat it every week.",
    ),
    (
        "Weekly client update",
        "Write my weekly client update. Ask me who it's for and where the news comes from, draft it once as a Word file so I can check it, then offer to repeat it every week.",
    ),
    (
        "Research a topic into notes",
        "Research a topic for me and write it up as short notes with links to the sources. Ask me the topic and what I need it for, do it once so I can check it, then offer to repeat it every week with what's new.",
    ),
    (
        "Fill a template for each client",
        "Fill my template for each new client or order. Ask me where the template and the list are, make the documents once so I can check them, then offer to repeat it.",
    ),
];
/// The ready request for a choice made on the first screen.
pub(crate) fn job_request(job: &str) -> Option<&'static str> {
    JOBS.iter().find(|(label, _)| *label == job).map(|(_, request)| *request)
}

const JOB_IDS: [&str; 6] = [
    "onb_job_0",
    "onb_job_1",
    "onb_job_2",
    "onb_job_3",
    "onb_job_4",
    "onb_job_5",
];
const TILE_IDS: [&str; 3] = ["onb_tile_system", "onb_tile_light", "onb_tile_dark"];

const CARD_W: f32 = 520.0;
const CARD_PAD_X: f32 = 36.0;
/// Width of a full-width button inside the login card body.
const BTN_W: f32 = CARD_W - CARD_PAD_X * 2.0;
const ONB_CARD_W: f32 = 600.0;
const ONB_PAD: f32 = 36.0;
/// Two fit next to each other inside the card's 1px borders.
const JOB_W: f32 = (ONB_CARD_W - 2.0 - ONB_PAD * 2.0 - 8.0) / 2.0;

thread_local! {
    /// Auth control the pointer is over (UI thread only; Root has no field for it).
    static HOVERED: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// Auth control currently held down.
    static PRESSED: Cell<Option<&'static str>> = const { Cell::new(None) };
}

// ─────────────────────────── pointer feedback ───────────────────────────

fn is_hovered(id: &'static str) -> bool {
    HOVERED.with(|cell| cell.get() == Some(id))
}

fn is_pressed(id: &'static str) -> bool {
    PRESSED.with(|cell| cell.get() == Some(id))
}

// Macros (not helpers returning `impl Fn`) so `cx.listener` expands at the call site: its
// opaque return type captures the borrow of `cx` under Rust 2024 RPIT capture rules.
macro_rules! on_hover_change {
    ($id:expr, $cx:expr) => {
        $cx.listener(move |_this: &mut Root, hovered: &bool, _w: &mut Window, cx: &mut Context<Root>| {
            let id: &'static str = $id;
            let changed = HOVERED.with(|cell| {
                if *hovered {
                    if cell.get() == Some(id) {
                        false
                    } else {
                        cell.set(Some(id));
                        true
                    }
                } else if cell.get() == Some(id) {
                    cell.set(None);
                    true
                } else {
                    false
                }
            });
            if changed {
                cx.notify();
            }
        })
    };
}

macro_rules! press_down {
    ($id:expr, $cx:expr) => {
        $cx.listener(move |_this: &mut Root, _ev: &MouseDownEvent, _w: &mut Window, cx: &mut Context<Root>| {
            let id: &'static str = $id;
            let changed = PRESSED.with(|cell| {
                if cell.get() == Some(id) {
                    false
                } else {
                    cell.set(Some(id));
                    true
                }
            });
            if changed {
                cx.notify();
            }
        })
    };
}

macro_rules! press_up {
    ($id:expr, $cx:expr) => {
        $cx.listener(move |_this: &mut Root, _ev: &MouseUpEvent, _w: &mut Window, cx: &mut Context<Root>| {
            let id: &'static str = $id;
            let changed = PRESSED.with(|cell| {
                if cell.get() == Some(id) {
                    cell.set(None);
                    true
                } else {
                    false
                }
            });
            if changed {
                cx.notify();
            }
        })
    };
}

// ─────────────────────────── colors & motion ───────────────────────────

/// Multiply a palette color's alpha (palette tokens with `/70`, `/92`, … in Tailwind).
fn fade(color: Rgba, alpha: f32) -> Hsla {
    let c: Hsla = color.into();
    Hsla { a: (c.a * alpha).clamp(0.0, 1.0), ..c }
}

/// cubic-bezier(0.22, 1, 0.36, 1) — the house ease-out curve.
fn ease_house() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.22, 1.0, 0.36, 1.0)
}

/// cubic-bezier(0.25, 0.1, 0.25, 1) — the login word swap curve.
fn ease_word() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.25, 0.1, 0.25, 1.0)
}

/// easeOutBack for the little check-mark pop.
fn ease_out_back(t: f32) -> f32 {
    const C1: f32 = 1.70158;
    const C3: f32 = C1 + 1.0;
    let u = t - 1.0;
    1.0 + C3 * u * u * u + C1 * u * u
}

fn motion_policy(ms: u64) -> MotionTransition {
    MotionTransition::new(Duration::from_millis(ms)).ease(ease_house())
}

/// CSS-like color transition toward `target` (hover / selection colors).
fn tr_color(
    key: impl Into<motion::TransitionId>,
    target: Rgba,
    ms: u64,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Hsla {
    motion::transition(key, Hsla::from(target), motion_policy(ms), window, &mut *cx)
}

/// CSS-like scalar transition toward `target` (press amount).
fn tr_f32(
    key: impl Into<motion::TransitionId>,
    target: f32,
    ms: u64,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> f32 {
    motion::transition(key, target, motion_policy(ms), window, &mut *cx)
}

fn hover_color(
    channel: &'static str,
    id: &'static str,
    base: Rgba,
    hover: Rgba,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Hsla {
    let target = if is_hovered(id) { hover } else { base };
    tr_color(format!("{channel}:{id}"), target, 170, window, cx)
}

/// 0 → 1 while the control is held, eased over 140ms.
fn press_amount(id: &'static str, window: &mut Window, cx: &mut Context<Root>) -> f32 {
    let target = if is_pressed(id) { 1.0 } else { 0.0 };
    tr_f32(format!("press:{id}"), target, 140, window, cx)
}

fn card_shadow(p: Palette) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(20.), fade(p.shadow, 2.2))
            .blur_radius(px(60.))
            .spread_radius(px(-20.)),
        BoxShadow::new(px(0.), px(1.5), fade(p.shadow, 1.2))
            .blur_radius(px(6.))
            .spread_radius(px(-2.)),
    ]
}

fn italic_text(text: &str, color: Rgba) -> StyledText {
    StyledText::new(text.to_string()).with_highlights([(
        0..text.len(),
        HighlightStyle {
            font_style: Some(FontStyle::Italic),
            color: Some(color.into()),
            ..Default::default()
        },
    )])
}

// ─────────────────────────── ambience ───────────────────────────

/// Paper-sunken canvas with a soft fan of light rays from the left edge and the upstream
/// paper gradient overlay (4%/14%/68% light, 6%/18%/74% dark). `intensity` pulses 0.56..1.0.
fn ambience_backdrop(p: Palette, intensity: f32) -> Div {
    let tint: Hsla = if p.is_dark { rgb(0xd9fbff).into() } else { rgb(0x20312b).into() };
    let paper: Hsla = p.paper.into();
    let (a0, a1, tail) = if p.is_dark { (0.06, 0.18, 0.683) } else { (0.04, 0.14, 0.628) };

    let rays = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_rays(bounds, window, tint, intensity),
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full();

    div()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .bg(p.paper_sunken)
        .child(rays)
        // linear-gradient(90deg, paper a0 0%, paper a1 38%) — holds a1 after 38%.
        .child(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .right(px(0.))
                .bottom(px(0.))
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(paper.opacity(a0), 0.0),
                    linear_color_stop(paper.opacity(a1), 0.38),
                )),
        )
        // Remainder of the ramp: transparent at 38% → paper at 100% (lands on 68% / 74% total).
        .child(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .right(px(0.))
                .bottom(px(0.))
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(paper.opacity(0.0), 0.38),
                    linear_color_stop(paper.opacity(tail), 1.0),
                )),
        )
}

/// Fanned rays from an origin just outside the left edge (raysOrigin="left").
fn paint_rays(bounds: Bounds<Pixels>, window: &mut Window, tint: Hsla, intensity: f32) {
    let w: f32 = f32::from(bounds.size.width);
    let h: f32 = f32::from(bounds.size.height);
    if w < 1.0 || h < 1.0 {
        return;
    }
    let ox = bounds.origin.x - px(w * 0.14);
    let oy = bounds.origin.y + px(h * 0.5);
    let len = w * 1.62;
    let glow = (0.115 * intensity).clamp(0.0, 0.22);
    let fill = linear_gradient(
        90.0,
        linear_color_stop(tint.opacity(glow), 0.0),
        linear_color_stop(tint.opacity(0.0), 0.70),
    );
    // (centre angle in degrees from +x, half spread in degrees)
    const RAYS: &[(f32, f32)] = &[
        (-34.0, 1.2),
        (-27.5, 2.6),
        (-21.0, 1.3),
        (-14.5, 2.2),
        (-8.5, 1.1),
        (-2.5, 2.8),
        (3.5, 1.4),
        (9.5, 2.3),
        (16.0, 1.2),
        (22.5, 2.5),
        (29.0, 1.3),
        (35.0, 1.8),
    ];
    for (angle, half) in RAYS {
        let a1 = (angle - half).to_radians();
        let a2 = (angle + half).to_radians();
        let p1 = point(ox + px(len * a1.cos()), oy + px(len * a1.sin()));
        let p2 = point(ox + px(len * a2.cos()), oy + px(len * a2.sin()));
        let mut builder = PathBuilder::fill();
        builder.add_polygon(&[point(ox, oy), p1, p2], true);
        if let Ok(path) = builder.build() {
            window.paint_path(path, fill);
        }
    }
}

fn ambience_animated(p: Palette, id: &'static str, period_secs: u64, base: f32, swing: f32) -> AnyElement {
    let build = move |pulse: f32| -> Div { ambience_backdrop(p, pulse) };
    build(base)
        .with_animation(
            id,
            Animation::new(Duration::from_secs(period_secs))
                .repeat()
                .with_easing(move |d| base + swing * (d * std::f32::consts::TAU).sin())
                .with_max_fps(30.),
            move |_el, pulse| build(pulse),
        )
        .into_any_element()
}

// ─────────────────────────── icons ───────────────────────────

/// Official four-color Google "G" mark. GPUI's `svg()` renders each path as a
/// monochrome mask tinted by `text_color`, so the four upstream paths are
/// stacked as aligned layers over the same 24×24 viewBox.
fn google_g_icon(size: f32) -> AnyElement {
    let layer = |path: &'static str, color: Rgba| {
        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size(px(size))
            .child(svg().size(px(size)).path(path).text_color(color))
    };
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .child(layer("brand/google-blue.svg", rgba(0x4285f4ff)))
        .child(layer("brand/google-green.svg", rgba(0x34a853ff)))
        .child(layer("brand/google-yellow.svg", rgba(0xfbbc05ff)))
        .child(layer("brand/google-red.svg", rgba(0xea4335ff)))
        .into_any_element()
}

/// Busy spinner: a 250° arc at rotation `deg` on a `size` box. Safe while busy; idle otherwise.
fn spinner_arc(size: f32, color: Rgba, deg: f32) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let s = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            if s <= 0.0 {
                return;
            }
            let cx = bounds.origin.x + bounds.size.width * 0.5;
            let cy = bounds.origin.y + bounds.size.height * 0.5;
            let r = s * 0.36;
            let w = (s * 0.115).max(1.4);
            let a0 = deg.to_radians();
            let a1 = (deg + 250.0).to_radians();
            let at = |a: f32| point(cx + px(r * a.cos()), cy + px(r * a.sin()));
            let mut b = PathBuilder::stroke(px(w));
            b.move_to(at(a0));
            b.arc_to(point(px(r), px(r)), px(0.), true, true, at(a1));
            if let Ok(path) = b.build() {
                window.paint_path(path, solid_background(Hsla::from(color)));
            }
        },
    )
    .flex_none()
    .size(px(size))
    .into_any_element()
}

fn animated_spinner(id: &'static str, size: f32, color: Rgba) -> AnyElement {
    spinner_arc(size, color, 0.0)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(850)).repeat(),
            move |_el, d| spinner_arc(size, color, d * 360.0),
        )
        .into_any_element()
}

/// Check mark that pops in (size + fade with easeOutBack) when its element mounts.
fn pop_job_check(id: SharedString, p: Palette) -> AnyElement {
    let build = move |d: f32| -> Div {
        let s = 0.4 + 0.6 * d;
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(18.))
            .opacity(d.clamp(0.0, 1.0))
            .child(widgets::icon(IconName::Check, p.ink, 16.0 * s))
    };
    build(1.0)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(240)).with_easing(ease_out_back),
            move |_el, d| build(d),
        )
        .into_any_element()
}

fn pop_tile_check(id: SharedString, p: Palette) -> AnyElement {
    let build = move |d: f32| -> Div {
        let s = 0.4 + 0.6 * d;
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(16.))
            .rounded_full()
            .bg(p.ink)
            .opacity(d.clamp(0.0, 1.0))
            .child(widgets::icon(IconName::Check, p.paper, 10.0 * s))
    };
    build(1.0)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(240)).with_easing(ease_out_back),
            move |_el, d| build(d),
        )
        .into_any_element()
}

// ─────────────────────────── rotating word ───────────────────────────

/// Maps the 15s loop phase to `(word, y offset in px, opacity)`.
///
/// Each word holds for 2s, exits upward over 0.5s, then the next enters from below over 0.5s —
/// the framer-motion `AnimatePresence mode="wait"` swap. At delta 0 word 0 is at rest, so the
/// reduced-motion static state (delta 0 for repeating animations) is still the right word.
fn word_at(delta: f32, box_h: f32) -> (&'static str, f32, f32) {
    let n = ROTATING_WORDS.len();
    let total = delta.clamp(0.0, 0.999_9) * n as f32;
    let idx = (total.floor() as usize).min(n - 1);
    let p = total - total.floor();
    let t = p * WORD_MS;
    let out_start = WORD_MS - WORD_FADE_MS * 2.0;
    let in_start = WORD_MS - WORD_FADE_MS;
    let ease = ease_word();
    if t < out_start {
        (ROTATING_WORDS[idx], 0.0, 1.0)
    } else if t < in_start {
        let e = ease(((t - out_start) / WORD_FADE_MS).clamp(0.0, 1.0));
        (ROTATING_WORDS[idx], -box_h * e, 1.0 - e)
    } else {
        let e = ease(((t - in_start) / WORD_FADE_MS).clamp(0.0, 1.0));
        (ROTATING_WORDS[(idx + 1) % n], box_h * (1.0 - e), e)
    }
}

fn word_div(p: Palette, delta: f32, box_h: f32) -> Div {
    let (text, offset, opacity) = word_at(delta, box_h);
    div()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .size_full()
        // Clip vertically so the swap slides behind the mask, but let italic overhang show.
        .overflow_y_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .mt(px(offset))
                .opacity(opacity)
                .whitespace_nowrap()
                .child(italic_text(text, p.ink)),
        )
}

impl Root {
    fn logo_path(&self) -> &'static str {
        if self.palette.is_dark { "brand/zwork-paper.svg" } else { "brand/zwork-ink.svg" }
    }

    fn logo(&self, size: f32) -> AnyElement {
        let p = self.palette;
        svg()
            .path(self.logo_path())
            .flex_none()
            .size(px(size))
            .text_color(p.ink)
            .into_any_element()
    }

    /// Left editorial column: 90px logo + "Your agent for <italic rotating word>".
    fn login_left_visual(&self, p: Palette, right: f32, vw: f32) -> AnyElement {
        // Size the headline from the space actually available to the left of
        // the card. The longest rotating word ("weekly paperwork", Inter
        // italic at ~8.8px per font px) must fit with room on both sides or
        // it gets cut off in the roller.
        let avail_w = (vw - right - 80.0).clamp(0.0, 640.0);
        let head_size = ((avail_w - 12.0) / 9.0).clamp(34.0, 60.0);
        let box_h = head_size * WORD_BOX_EM;
        let word_w = avail_w.max(1.0);
        let word_box = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .h(px(box_h))
            .w(px(word_w))
            .child(
                // Invisible ghost keeps the roller sized to the widest swap (like upstream).
                div()
                    .invisible()
                    .whitespace_nowrap()
                    .child(italic_text("getting unstuck", p.ink)),
            )
            .child(
                word_div(p, 0.0, box_h).with_animation(
                    "login_rotating_word",
                    Animation::new(Duration::from_millis(ROTATING_WORDS.len() as u64 * WORD_MS as u64))
                        .repeat()
                        .with_max_fps(60.),
                    move |_el, d| word_div(p, d, box_h),
                ),
            );

        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .bottom(px(0.))
            .right(px(right))
            .flex()
            .items_center()
            .justify_center()
            .px(px(40.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(32.))
                    .w_full()
                    .max_w(px(640.))
                    .child(div().rounded(px(24.)).p(px(16.)).child(self.logo(90.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(8.))
                            .text_center()
                            .text_size(px(head_size))
                            .line_height(px(head_size * 1.0167))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(div().child("Your agent for"))
                            .child(word_box),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_login(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let signing_up = self.login_mode == LoginMode::SignUp;
        let busy = self.auth_busy;
        let viewport = window.viewport_size();
        let vw: f32 = f32::from(viewport.width);
        let vh: f32 = f32::from(viewport.height);
        let outer_pad = if vw >= 768.0 { 24.0 } else { 20.0 };
        let show_left = vw >= 1024.0;
        let left_right = if vw >= 1280.0 { 596.0 } else { 548.0 };
        let card_h = (vh - outer_pad * 2.0).max(0.0);
        // Card body viewport below the 56px header (border-box), used to center short content
        // while still letting tall content scroll from the top.
        let body_h = (card_h - 56.0).max(0.0);

        // ── Ambience + gradient overlay ─────────────────────────────────────────
        let ambiance = ambience_animated(p, "login_ambience", 7, 0.86, 0.14);

        // ── Right card ──────────────────────────────────────────────────────────
        // Header: logo + wordmark, with the caption cluster flush to the card's
        // top-right corner (upstream `CardWindowControls`: `-my-4 -mr-9`).
        let header = div()
            .id("login_card_drag")
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(56.))
            .pl(px(CARD_PAD_X))
            .border_b_1()
            .border_color(fade(p.line, 0.7))
            // Upstream header is the window drag region (CardWindowControls sits at its right).
            // On Windows the native caption hit test needs the Drag control area too;
            // `start_window_move` alone is a no-op on that backend.
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this: &mut Root, _ev: &MouseDownEvent, window: &mut Window, _cx: &mut Context<Root>| {
                    window.start_window_move();
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.logo(20.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("zWork"),
                    ),
            )
            .child(self.card_caption_cluster(window, cx));

        // Header copy: eyebrow rule + WELCOME, headline, subtitle.
        let header_copy = div()
            .flex()
            .flex_col()
            .w_full()
            .mb(px(18.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mb(px(10.))
                    .child(div().w(px(16.)).h(px(1.)).bg(p.line_strong))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink_muted)
                            .child("WELCOME"),
                    ),
            )
            .child(
                div()
                    .text_size(px(28.))
                    .line_height(px(33.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child(if signing_up { "Create your account" } else { "Welcome back" }),
            )
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(14.))
                    .line_height(px(24.))
                    .text_color(p.ink_muted)
                    .child(if signing_up {
                        "Start free. Sync your plan, settings and usage."
                    } else {
                        "Pick up where you left off."
                    }),
            );

        // Fields.
        let field = |label: &'static str, input: AnyElement| -> Div {
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child(label),
                )
                .child(input)
        };
        let mut fields = div().flex().flex_col().gap(px(12.)).w_full();
        if signing_up {
            let name_field = field("Name", widgets::input_box(&p, &self.login_name))
                .with_animation(
                    "login_name_field",
                    Animation::new(Duration::from_millis(240)).with_easing(ease_house()),
                    |el: Div, d| el.opacity(d).mt(px(-4.0 * (1.0 - d))),
                );
            fields = fields.child(name_field);
        }
        fields = fields
            .child(field("Email", widgets::input_box(&p, &self.login_email)))
            .child(field("Password", widgets::input_box(&p, &self.login_password)));

        // Error banner (line-strong on paper-sunken, ink text — upstream error style).
        let error_box = self.auth_error.as_ref().map(|err| {
            div()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(p.line_strong)
                .bg(p.paper_sunken)
                .px(px(12.))
                .py(px(8.))
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(p.ink)
                .child(err.clone())
                .with_animation(
                    "login_error_in",
                    Animation::new(Duration::from_millis(200)).with_easing(ease_house()),
                    |el: Div, d| el.opacity(d).mt(px(12.0 * d)),
                )
                .into_any_element()
        });

        // Primary submit: h-44 rounded-xl bg-ink, hover ink-soft, press shrinks to ~0.97.
        let submit_label: SharedString = if busy {
            if signing_up { "Creating account…" } else { "Signing in…" }
        } else if signing_up {
            "Create account"
        } else {
            "Sign in"
        }
        .into();
        let submit_bg = hover_color(
            "sbg",
            "login_submit",
            p.ink,
            if busy { p.ink } else { p.ink_soft },
            window,
            cx,
        );
        let press = press_amount("login_submit", window, cx);
        let mut submit = div()
            .id("login_submit")
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            // Press = shrink to ~0.97 inside a constant footprint (margins grow, box shrinks).
            .w(px(BTN_W - 13.4 * press))
            .h(px(44.0 - 1.32 * press))
            .ml(px(6.7 * press))
            .mr(px(6.7 * press))
            .mt(px(12.0 + 0.66 * press))
            .mb(px(0.66 * press))
            .rounded(px(12.))
            .bg(submit_bg)
            .text_color(p.paper)
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM);
        if !busy {
            submit = submit
                .cursor_pointer()
                .on_hover(on_hover_change!("login_submit", cx))
                .on_mouse_down(MouseButton::Left, press_down!("login_submit", cx))
                .on_mouse_up(MouseButton::Left, press_up!("login_submit", cx))
                .on_mouse_up_out(MouseButton::Left, press_up!("login_submit", cx))
                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.login_submit(cx)));
        } else {
            submit = submit.opacity(0.6);
        }
        if busy {
            submit = submit
                .child(animated_spinner("login_submit_spin", 16.0, p.paper))
                .child(submit_label);
        } else {
            submit = submit.child(submit_label);
        }

        // Divider "or".
        let or_row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .mt(px(12.))
            .child(div().flex_1().h(px(1.)).bg(p.line))
            .child(div().text_size(px(11.5)).text_color(p.ink_faint).child("or"))
            .child(div().flex_1().h(px(1.)).bg(p.line));

        // Google button: rounded-xl border-line bg-paper-raised, hover line-strong + sunken.
        let g_bg = hover_color(
            "gbg",
            "login_google",
            p.paper_raised,
            if busy { p.paper_raised } else { p.paper_sunken },
            window,
            cx,
        );
        let g_bd = hover_color(
            "gbd",
            "login_google",
            p.line,
            if busy { p.line } else { p.line_strong },
            window,
            cx,
        );
        let g_press = press_amount("login_google", window, cx);
        let mut google = div()
            .id("login_google")
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .w(px(BTN_W - 13.4 * g_press))
            .h(px(44.0 - 1.32 * g_press))
            .ml(px(6.7 * g_press))
            .mr(px(6.7 * g_press))
            .mt(px(12.0 + 0.66 * g_press))
            .mb(px(0.66 * g_press))
            .rounded(px(12.))
            .border_1()
            .border_color(g_bd)
            .bg(g_bg)
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink);
        if !busy {
            google = google
                .cursor_pointer()
                .on_hover(on_hover_change!("login_google", cx))
                .on_mouse_down(MouseButton::Left, press_down!("login_google", cx))
                .on_mouse_up(MouseButton::Left, press_up!("login_google", cx))
                .on_mouse_up_out(MouseButton::Left, press_up!("login_google", cx))
                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.login_google(cx)));
        } else {
            google = google.opacity(0.6);
        }
        if busy {
            google = google
                .child(animated_spinner("login_google_spin", 16.0, p.ink_muted))
                .child("Connecting to Google…");
        } else {
            google = google.child(google_g_icon(20.)).child("Continue with Google");
        }

        // Mode toggle.
        let toggle_bg = hover_color(
            "tbg",
            "login_toggle_mode",
            rgba(0x00000000),
            p.overlay_hover,
            window,
            cx,
        );
        let toggle_link = div()
            .id("login_toggle_mode")
            .px(px(6.))
            .py(px(2.))
            .rounded(px(6.))
            .bg(toggle_bg)
            .cursor_pointer()
            .text_color(p.ink)
            .font_weight(FontWeight::MEDIUM)
            .on_hover(on_hover_change!("login_toggle_mode", cx))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.login_mode = if this.login_mode == LoginMode::SignUp {
                    LoginMode::SignIn
                } else {
                    LoginMode::SignUp
                };
                this.auth_error = None;
                cx.notify();
            }))
            .child(if signing_up { "Sign in" } else { "Create an account" });
        let toggle_row = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(2.))
            .mt(px(12.))
            .text_size(px(12.5))
            .text_color(p.ink_muted)
            .child(if signing_up { "Already have an account?" } else { "New to zWork?" })
            .child(toggle_link);

        // Local mode: ghost link + note.
        let local_bg = hover_color(
            "lbg",
            "login_local",
            rgba(0x00000000),
            if busy { rgba(0x00000000) } else { p.overlay_hover },
            window,
            cx,
        );
        let local_fg = hover_color(
            "lfg",
            "login_local",
            p.ink_soft,
            if busy { p.ink_soft } else { p.ink },
            window,
            cx,
        );
        let mut local_btn = div()
            .id("login_local")
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.))
            .py(px(7.))
            .rounded(px(10.))
            .bg(local_bg)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(local_fg)
            .child("Continue without an account");
        if !busy {
            local_btn = local_btn
                .cursor_pointer()
                .on_hover(on_hover_change!("login_local", cx))
                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.continue_local(cx)));
        } else {
            local_btn = local_btn.opacity(0.45);
        }
        let local = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .mt(px(12.))
            .child(local_btn)
            .child(
                div()
                    .px(px(6.))
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(p.ink_faint)
                    .text_center()
                    .child("Local mode skips cloud sign-in. Add your own model API key in Settings."),
            );

        // Footer note.
        let footer_note = div()
            .mt(px(16.))
            .text_size(px(11.5))
            .text_color(p.ink_faint)
            .text_center()
            .child("Free to start • No credit card required");

        // Body content: fade + rise, 380ms after a 100ms delay, house curve.
        let body_block = div()
            .flex()
            .flex_col()
            .w_full()
            .child(header_copy)
            .child(fields)
            .when_some(error_box, |d, e| d.child(e))
            .child(submit)
            .child(or_row)
            .child(google)
            .child(toggle_row)
            .child(div().mt(px(16.)).h(px(1.)).w_full().bg(p.line_soft))
            .child(local)
            .child(footer_note)
            .with_animations(
                "login_body_in",
                vec![
                    Animation::new(Duration::from_millis(100)),
                    Animation::new(Duration::from_millis(380)).with_easing(ease_house()),
                ],
                |el: Div, ix: usize, d: f32| {
                    if ix == 0 {
                        el.opacity(0.0).mt(px(10.0))
                    } else {
                        el.opacity(d).mt(px(10.0 * (1.0 - d)))
                    }
                },
            );

        let body_scroll = div()
            .id("login_card_body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .w_full()
                    .min_h(px(body_h))
                    .px(px(CARD_PAD_X))
                    .py(px(22.))
                    .child(body_block),
            );

        // Card: max-w 520, full height, rounded-2xl, border-line/80, paper-raised, soft shadow.
        let card = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .max_w(px(CARD_W))
            .h(px(card_h.max(0.0)))
            .rounded(px(16.))
            .border_1()
            .border_color(fade(p.line, 0.8))
            .bg(fade(p.paper_raised, 0.95))
            .shadow(card_shadow(p))
            .overflow_hidden()
            .child(header)
            .child(body_scroll)
            .with_animation(
                "login_card_in",
                Animation::new(Duration::from_millis(450)).with_easing(ease_house()),
                |el: Div, d| el.opacity(d).mr(px(-20.0 * (1.0 - d))),
            );

        let content = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .size_full()
            .px(px(outer_pad))
            .py(px(outer_pad))
            .child(card);

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.paper)
            .child(ambiance);
        if show_left {
            root = root.child(self.login_left_visual(p, left_right, vw));
        }
        // EarlyScreenChrome (`controlsInCard`): the 20px gutter above the card
        // is a drag strip; the card header below carries Drag too.
        root.child(content)
            .child(
                div()
                    .id("login_top_drag")
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(px(0.))
                    .h(px(20.))
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(
                            |_this: &mut Root, _ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Root>| {
                                window.start_window_move();
                                cx.stop_propagation();
                            },
                        ),
                    ),
            )
            .into_any_element()
    }

    // ─────────────────────────── onboarding ───────────────────────────

    /// One look tile from ThemeTiles.tsx: 92px wide, 58px preview with an inner surface card
    /// (two text lines + accent dot), 2px accent ring when selected, label below.
    fn look_tile(
        &self,
        idx: usize,
        label: &'static str,
        value: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let active = self.prefs.theme == value;
        let id = TILE_IDS[idx];

        let light = Palette::light();
        let dark = Palette::dark();
        // (surface, text, accent, backdrop gradient)
        let (surface, text, accent, backdrop): (Hsla, Hsla, Hsla, Option<Background>) = match idx {
            0 => (
                light.paper.into(),
                light.ink.into(),
                light.chart_2.into(),
                Some(linear_gradient(
                    110.0,
                    linear_color_stop(light.paper, 0.5),
                    linear_color_stop(dark.paper_raised, 0.5),
                )),
            ),
            1 => (light.paper.into(), light.ink.into(), light.chart_2.into(), None),
            _ => (dark.paper_raised.into(), dark.ink.into(), dark.chart_2.into(), None),
        };

        let transparent = rgba(0x00000000);
        let hovered = is_hovered(id);
        let ring = tr_color(
            format!("tring:{id}"),
            if active { p.accent } else { transparent },
            240,
            window,
            cx,
        );
        let border = tr_color(
            format!("tbd:{id}"),
            if active {
                transparent
            } else if hovered {
                p.line_strong
            } else {
                p.line
            },
            180,
            window,
            cx,
        );
        let label_fg = tr_color(format!("tfg:{id}"), if active { p.ink } else { p.ink_muted }, 180, window, cx);
        let press = press_amount(id, window, cx);

        let line_strong = Hsla { a: text.a * 0.85, ..text };
        let line_soft = Hsla { a: text.a * 0.4, ..text };

        let mut preview = div()
            .relative()
            .flex()
            .flex_col()
            .justify_end()
            .w_full()
            .h(px(58.0 - 1.8 * press))
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .p(px(6.))
            .overflow_hidden();
        preview = match backdrop {
            Some(gradient) => preview.bg(gradient),
            None => preview.bg(surface),
        };
        preview = preview
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(4.))
                    .w_full()
                    .h(px(34.))
                    .rounded(px(6.))
                    .px(px(6.))
                    .bg(surface)
                    .child(div().h(px(3.)).w(relative(0.75)).rounded_full().bg(line_strong))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(div().h(px(3.)).w(relative(0.5)).rounded_full().bg(line_soft))
                            .child(div().flex_1())
                            .child(div().size(px(8.)).rounded_full().bg(accent)),
                    ),
            )
            .when(active, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .child(pop_tile_check(SharedString::from(format!("tile_check:{label}")), p)),
                )
            });

        div()
            .id(id)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .w(px(92.))
            .cursor_pointer()
            .on_hover(on_hover_change!(id, cx))
            .on_mouse_down(MouseButton::Left, press_down!(id, cx))
            .on_mouse_up(MouseButton::Left, press_up!(id, cx))
            .on_mouse_up_out(MouseButton::Left, press_up!(id, cx))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                this.set_theme(value, cx);
            }))
            // 2px ring wrapper (gap 2 + inner radius 8 = outer radius 10).
            .child(
                div()
                    .rounded(px(10.))
                    .p(px(2.))
                    .w(px(92.0 - 2.8 * press))
                    .bg(ring)
                    .child(preview),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(label_fg)
                    .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(label),
            )
            .into_any_element()
    }

    pub(crate) fn render_onboarding(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let selected_job = self.onboard_job.clone();
        let viewport = window.viewport_size();
        let vw: f32 = f32::from(viewport.width);
        let vh: f32 = f32::from(viewport.height);
        let pad = if vw >= 768.0 { ONB_PAD } else { 24.0 };

        // ── Ambience (same rays, a touch calmer) ────────────────────────────────
        let ambiance = ambience_animated(p, "onboarding_ambience", 8, 0.70, 0.14);

        // ── Job choices (CHORES, two columns) ───────────────────────────────────
        let mut job_grid = div().flex().flex_row().flex_wrap().gap(px(8.)).w_full().mt(px(12.));
        for (i, (job, _)) in JOBS.iter().enumerate() {
            let id = JOB_IDS[i];
            let active = selected_job.as_deref() == Some(*job);
            let hovered = is_hovered(id);
            let border = tr_color(
                format!("jbd:{id}"),
                if active || hovered { p.line_strong } else { p.line },
                160,
                window,
                cx,
            );
            let bg = tr_color(
                format!("jbg:{id}"),
                if active { p.paper_sunken } else { p.paper_raised },
                160,
                window,
                cx,
            );
            let press = press_amount(id, window, cx);
            let job_label = *job;
            let cell = div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .w(px(JOB_W - 7.8 * press))
                .ml(px(3.9 * press))
                .mr(px(3.9 * press))
                .mt(px(0.6 * press))
                .mb(px(0.6 * press))
                .px(px(14.))
                // Vertical padding shrinks while mt/mb grow: the press sink stays in place.
                .py(px(10.0 - 0.6 * press))
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_size(px(13.5))
                .text_color(p.ink)
                .cursor_pointer()
                .on_hover(on_hover_change!(id, cx))
                .on_mouse_down(MouseButton::Left, press_down!(id, cx))
                .on_mouse_up(MouseButton::Left, press_up!(id, cx))
                .on_mouse_up_out(MouseButton::Left, press_up!(id, cx))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    if this.onboard_job.as_deref() == Some(job_label) {
                        this.onboard_job = None;
                    } else {
                        this.onboard_job = Some(job_label.to_string());
                    }
                    cx.notify();
                }))
                .child(job_label)
                .when(active, |d| {
                    d.child(pop_job_check(SharedString::from(format!("job_check:{job_label}")), p))
                });
            job_grid = job_grid.child(cell);
        }

        // ── Look tiles ──────────────────────────────────────────────────────────
        let tiles_row = div()
            .flex()
            .flex_row()
            .gap(px(8.))
            .mt(px(12.))
            .child(self.look_tile(0, "System", "system", window, cx))
            .child(self.look_tile(1, "Light", "light", window, cx))
            .child(self.look_tile(2, "Dark", "dark", window, cx));

        // ── Start pill ──────────────────────────────────────────────────────────
        let start_bg = hover_color("obg", "onb_start", p.ink, p.ink_soft, window, cx);
        let start_press = press_amount("onb_start", window, cx);
        let start = div()
            .id("onb_start")
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .w(px(100.0 - 3.0 * start_press))
            .h(px(40.0 - 1.2 * start_press))
            .ml(px(1.5 * start_press))
            .mr(px(1.5 * start_press))
            .mt(px(0.6 * start_press))
            .mb(px(0.6 * start_press))
            .rounded_full()
            .bg(start_bg)
            .text_color(p.paper)
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .shadow_sm()
            .cursor_pointer()
            .on_hover(on_hover_change!("onb_start", cx))
            .on_mouse_down(MouseButton::Left, press_down!("onb_start", cx))
            .on_mouse_up(MouseButton::Left, press_up!("onb_start", cx))
            .on_mouse_up_out(MouseButton::Left, press_up!("onb_start", cx))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.complete_onboarding(false, cx)))
            .child("Start")
            .child(widgets::icon(IconName::ArrowRight, p.paper, 14.));

        let footer = div()
            .flex()
            .flex_row()
            .justify_end()
            .items_center()
            .w_full()
            .flex_none()
            .px(px(pad))
            .pt(px(16.))
            .pb(px(pad - 8.0))
            .child(start);

        // ── Card ────────────────────────────────────────────────────────────────
        // The choices scroll in a short window; Start stays in view.
        let (top, bottom) = (48.0, 24.0);
        let content = div().id("onboarding_scroll").flex().flex_col().w_full().min_h(px(0.)).overflow_y_scroll().px(px(pad)).pt(px(pad)).pb(px(16.));
        let card = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(ONB_CARD_W))
            .max_h(px(vh - top - bottom))
            .rounded(px(16.))
            .border_1()
            .border_color(fade(p.line, 0.8))
            .bg(fade(p.paper_raised, 0.95))
            .shadow(card_shadow(p))
            .child(
                content
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(self.logo(20.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child("zWork"),
                        ),
                )
                .child(
                    div()
                        .mt(px(24.))
                        .font_family("Instrument Serif")
                        .text_size(px(34.))
                        .line_height(px(37.5))
                        .text_color(p.ink)
                        .child("Welcome to zWork."),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .text_size(px(14.))
                        .line_height(px(24.))
                        .text_color(p.ink_muted)
                        .child("Two quick choices and you're in."),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .mt(px(28.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(JOB_QUESTION),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .text_size(px(12.5))
                                .text_color(p.ink_muted)
                                .child("Pick one to start with, or skip it."),
                        )
                        .child(job_grid),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .mt(px(28.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child("Pick a look"),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .text_size(px(12.5))
                                .text_color(p.ink_muted)
                                .child("More colors in Settings, any time."),
                        )
                        .child(tiles_row),
                ),
            )
            .child(footer)
            .with_animation(
                "onboarding_card_in",
                Animation::new(Duration::from_millis(400)).with_easing(ease_house()),
                |el: Div, d| el.opacity(d).mt(px(8.0 * (1.0 - d))),
            )
            .into_any_element();

        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.paper)
            .child(ambiance)
            .child(div().flex().flex_col().items_center().justify_center().size_full().px(px(16.)).pt(px(top)).pb(px(bottom)).child(card))
            // EarlyScreenChrome: 48px drag strip across the top (caption cluster paints on top).
            .child(
                div()
                    .id("onboarding_drag")
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(px(0.))
                    .h(px(48.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(
                            |_this: &mut Root, _ev: &MouseDownEvent, window: &mut Window, _cx: &mut Context<Root>| {
                                window.start_window_move();
                            },
                        ),
                    ),
            )
            .into_any_element()
    }
}
