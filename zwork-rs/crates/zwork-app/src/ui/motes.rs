//! Motes page: zWork's take on ChatGPT's "Dots" — an iMessage-style chat with
//! a small always-on helper that has a name, a living gradient face that
//! blinks, glances, bobs and reacts, a standing focus and its own three-dot
//! menu.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::app::Root;
use crate::model::{s, Role, UiSubagent};
use crate::theme::Palette;
use crate::ui::sidebar::rel_time;
use crate::ui::widgets;

const DEFAULT_LOOKS: &[(&str, &str)] = &[
    ("aurora", "Aurora"),
    ("ember", "Ember"),
    ("moss", "Moss"),
    ("tide", "Tide"),
    ("dusk", "Dusk"),
    ("rose", "Rose"),
    ("gold", "Gold"),
];

fn with_opacity(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

/// (start, end, glow) colours for a look id. The orb is a physical object, so
/// the same vivid gradient reads well on both light and dark backgrounds.
fn look_colors(look: &str, paused: bool) -> (Rgba, Rgba, Rgba) {
    if paused {
        return (rgb(0xf0f0f0), rgb(0x9c9ca4), rgb(0x9c9ca4));
    }
    match look {
        "ember" => (rgb(0xfff0d8), rgb(0xff8a4c), rgb(0xff8a4c)),
        "moss" => (rgb(0xe8faea), rgb(0x43b97f), rgb(0x43b97f)),
        "tide" => (rgb(0xe2f6ff), rgb(0x35a8ec), rgb(0x35a8ec)),
        "dusk" => (rgb(0xf2e7ff), rgb(0x9b6bff), rgb(0x9b6bff)),
        "rose" => (rgb(0xffe8f1), rgb(0xff6f9f), rgb(0xff6f9f)),
        "gold" => (rgb(0xfff4cf), rgb(0xf0b429), rgb(0xf0b429)),
        _ => (rgb(0xf4f6ff), rgb(0x6f8cff), rgb(0x6f8cff)),
    }
}

/// Facial expression for the mote's gradient face.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoteMood {
    /// Resting: blinks now and then.
    Calm,
    /// Typing in the composer: taller eyes, glancing around curiously.
    Curious,
    /// Waiting on the first token: eyes glance around expectantly.
    Thinking,
    /// Streaming a reply: eyes wiggle along.
    Chatty,
    /// Paused: eyes closed.
    Sleepy,
}

/// A little personality tagline tied to each look.
pub(crate) fn look_tagline(look: &str) -> &'static str {
    match look {
        "ember" => "Warm, energetic and a little sparky.",
        "moss" => "Grounded, patient and quietly dependable.",
        "tide" => "Cool-headed, clear and always in your corner.",
        "dusk" => "Calm, thoughtful and good at untangling things.",
        "rose" => "Gentle, encouraging and quietly optimistic.",
        "gold" => "Sunny, upbeat and quick with a good idea.",
        _ => "Bright, curious and up for anything.",
    }
}

fn look_label(look: &str) -> &'static str {
    DEFAULT_LOOKS
        .iter()
        .find(|(id, _)| *id == look)
        .map(|(_, label)| *label)
        .unwrap_or("Aurora")
}

/// Smooth 0 → 1 → 0 wave over the unit interval with zero velocity at both
/// ends (raised cosine). Using this instead of `sin(pi * t)` avoids the visible
/// kink a sine pulse has when it starts and stops.
fn smooth_pulse(t: f32) -> f32 {
    0.5 - 0.5 * (t * std::f32::consts::TAU).cos()
}

/// Smooth 0 → 1 → 0 → 1 cubic easing with zero velocity at both ends.
fn ease_in_out_cubic(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if p < 0.5 {
        4.0 * p * p * p
    } else {
        1.0 - (-2.0 * p + 2.0).powi(3) / 2.0
    }
}

/// Piecewise keyframe curve over one normalized cycle: every move eases in and
/// out, and equal neighbouring values hold still (zero velocity at each boundary).
fn keyframed(t: f32, keys: &[(f32, f32)]) -> f32 {
    let t = t.rem_euclid(1.0);
    for w in keys.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if t <= t1 {
            let span = t1 - t0;
            if span <= f32::EPSILON {
                return v1;
            }
            let p = ((t - t0) / span).clamp(0.0, 1.0);
            return v0 + (v1 - v0) * ease_in_out_cubic(p);
        }
    }
    keys.last().map(|k| k.1).unwrap_or(0.0)
}

/// Curious: rest, glance left and hold, back to centre, glance right and hold.
const GLANCE_X: &[(f32, f32)] = &[
    (0.00, 0.0),
    (0.18, 0.0),
    (0.25, -1.0),
    (0.43, -1.0),
    (0.52, 0.0),
    (0.62, 0.0),
    (0.69, 1.0),
    (0.87, 1.0),
    (0.97, 0.0),
    (1.00, 0.0),
];
const GLANCE_Y: &[(f32, f32)] = &[
    (0.00, 0.0),
    (0.18, 0.0),
    (0.25, -0.5),
    (0.43, -0.5),
    (0.52, 0.0),
    (0.62, 0.0),
    (0.69, -0.5),
    (0.87, -0.5),
    (0.97, 0.0),
    (1.00, 0.0),
];

/// Thinking: slower glances up-left, rest, then up-right, then back to rest.
const THINK_X: &[(f32, f32)] = &[
    (0.00, 0.25),
    (0.14, 0.25),
    (0.24, -0.8),
    (0.42, -0.8),
    (0.52, 0.1),
    (0.64, 0.1),
    (0.74, 0.9),
    (0.90, 0.9),
    (0.98, 0.25),
    (1.00, 0.25),
];
const THINK_Y: &[(f32, f32)] = &[
    (0.00, -0.3),
    (0.14, -0.3),
    (0.24, -1.0),
    (0.42, -1.0),
    (0.52, -0.3),
    (0.64, -0.3),
    (0.74, -1.0),
    (0.90, -1.0),
    (0.98, -0.3),
    (1.00, -0.3),
];

/// Calm faces blink once per this many ticks of the app's 500 ms clock (4.5 s).
const BLINK_EVERY_TICKS: u64 = 9;
static BLINK_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Called on each app tick while the Motes page shows; true when calm faces
/// should blink now. A blink is a short one-shot animation, so between blinks
/// nothing asks for frames and the window sits still.
pub(crate) fn blink_due() -> bool {
    BLINK_TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % BLINK_EVERY_TICKS == BLINK_EVERY_TICKS - 1
}

fn blink_seq() -> u64 {
    BLINK_TICKS.load(std::sync::atomic::Ordering::Relaxed) / BLINK_EVERY_TICKS
}

/// Eye height during a blink cycle (`t` in 0..1 over one cycle). The lid closes
/// and reopens along a raised cosine so the blink eases in and out softly.
fn blink_height(t: f32, base_h: f32) -> f32 {
    let start = 0.84;
    let span = 0.08;
    if t < start || t >= start + span {
        base_h
    } else {
        lid((t - start) / span, base_h)
    }
}

/// Eye height at point `p` (0..1) of one blink: closes 90% along a raised cosine.
fn lid(p: f32, h: f32) -> f32 {
    h * (1.0 - 0.9 * smooth_pulse(p.clamp(0.0, 1.0)))
}

fn build_face(
    anim_key: Option<&str>,
    look: &str,
    size: f32,
    paused: bool,
    mood: MoteMood,
) -> AnyElement {
    let mood = if paused { MoteMood::Sleepy } else { mood };
    let (a, b, _) = look_colors(look, paused);
    let anim: Option<String> = anim_key.map(|s| s.to_string());

    let (w_scale, h_scale, eye_opacity) = match mood {
        MoteMood::Calm => (1.0, 1.0, 0.94),
        MoteMood::Curious => (1.04, 1.1, 0.96),
        MoteMood::Thinking => (1.0, 1.06, 0.96),
        MoteMood::Chatty => (1.0, 1.02, 0.96),
        MoteMood::Sleepy => (1.12, 0.2, 0.72),
    };
    let eye_w = (size * 0.155 * w_scale).round().max(2.0);
    let eye_h = (size * 0.27 * h_scale).round().max(2.0);
    let gap = (size * 0.13).round().max(1.5);

    // One animation per eye drives both blinking and looking around, so the
    // two eyes share a synced clock and never fight separate wrappers.
    let make_eye = |side: &str, phase: f32| -> AnyElement {
        let base = div()
            .flex_none()
            .w(px(eye_w))
            .h(px(eye_h))
            .rounded(px(eye_w * 0.5))
            .bg(with_opacity(rgb(0xffffff), eye_opacity));
        let Some(key) = anim.as_deref() else {
            return base.into_any_element();
        };
        let id = SharedString::from(format!("mote_eye_{key}_{side}"));
        match mood {
            MoteMood::Sleepy => base.into_any_element(),
            MoteMood::Chatty => base
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(1120))
                        .repeat_synced()
                        .with_easing(|t| t),
                    move |d: Div, t| {
                        // Gentle, slow swell instead of a busy fast wiggle.
                        let wobble = ((t + phase) * std::f32::consts::TAU).sin();
                        d.h(px((eye_h * (0.96 + 0.14 * wobble)).max(2.0)))
                    },
                )
                .into_any_element(),
            MoteMood::Curious => {
                let amp_x = (size * 0.060).max(1.5);
                let amp_y = (size * 0.030).max(0.8);
                base.with_animation(
                    id,
                    Animation::new(Duration::from_millis(5600))
                        .repeat_synced()
                        .with_easing(|t| t),
                    move |d: Div, t| {
                        let x = keyframed(t, GLANCE_X) * amp_x;
                        let y = keyframed(t, GLANCE_Y) * amp_y;
                        d.relative()
                            .left(px(x))
                            .top(px(y))
                            .h(px(blink_height(t, eye_h).max(1.5)))
                    },
                )
                .into_any_element()
            }
            MoteMood::Thinking => {
                let amp_x = (size * 0.042).max(1.1);
                let amp_y = (size * 0.034).max(0.9);
                base.with_animation(
                    id,
                    Animation::new(Duration::from_millis(6400))
                        .repeat_synced()
                        .with_easing(|t| t),
                    move |d: Div, t| {
                        let x = keyframed(t, THINK_X) * amp_x;
                        let y = keyframed(t, THINK_Y) * amp_y;
                        d.relative()
                            .left(px(x))
                            .top(px(y))
                            .h(px(blink_height(t, eye_h).max(1.5)))
                    },
                )
                .into_any_element()
            }
            // A new id per blink restarts the one-shot animation (the lid's 8% of the old 4.4 s loop).
            MoteMood::Calm => base
                .with_animation(
                    SharedString::from(format!("{id}_{}", blink_seq())),
                    Animation::new(Duration::from_millis(352)).with_easing(|t| t),
                    move |d: Div, t| d.h(px(lid(t, eye_h).max(1.5))),
                )
                .into_any_element(),
        }
    };

    let eyes_base = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(gap))
        .child(make_eye("l", 0.0))
        .child(make_eye("r", 0.5));

    // Animated eyes move themselves (above). Static faces (sidebar glyph, look
    // swatches) keep the small fixed pose for their expression instead.
    let eyes: AnyElement = match mood {
        MoteMood::Sleepy => eyes_base.relative().top(px(size * 0.012)).into_any_element(),
        _ if anim.is_none() => match mood {
            MoteMood::Curious => eyes_base.relative().left(px(size * 0.02)).into_any_element(),
            MoteMood::Thinking => eyes_base.relative().left(px(size * 0.018)).into_any_element(),
            _ => eyes_base.into_any_element(),
        },
        _ => eyes_base.into_any_element(),
    };

    let hl = div()
        .absolute()
        .top(px((size * 0.13).round()))
        .left(px((size * 0.2).round()))
        .size(px((size * 0.24).round()))
        .rounded_full()
        .bg(with_opacity(rgb(0xffffff), 0.32));

    let face = div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(linear_gradient(
            145.0,
            linear_color_stop(a, 0.0),
            linear_color_stop(b, 1.0),
        ))
        .border_1()
        .border_color(with_opacity(rgb(0xffffff), 0.22))
        .when(mood == MoteMood::Sleepy, |d| d.opacity(0.74))
        .child(hl)
        .child(eyes);

    // Faces stay put — no up/down bobbing. Liveliness comes from blinking,
    // glancing eyes and expressions instead.
    face.into_any_element()
}

/// Hand-drawn mini mote face (gradient head + two glowing eyes). Static, used
/// for the sidebar nav icon, look swatches and small avatars so the whole app
/// shares one recognizable mote mark.
pub(crate) fn mote_face_glyph(look: &str, size: f32, paused: bool) -> AnyElement {
    build_face(None, look, size, paused, MoteMood::Calm)
}

/// Living version of the mote face: blinks, glances around and shows an
/// expression for the current mood. `key` keeps animations distinct when
/// several faces are on screen at once.
pub(crate) fn mote_face_animated(
    key: &str,
    look: &str,
    size: f32,
    paused: bool,
    mood: MoteMood,
) -> AnyElement {
    build_face(Some(key), look, size, paused, mood)
}

fn hour_now() -> u32 {
    use chrono::Timelike;
    chrono::Local::now().hour()
}

fn empty_state_heading(name: &str) -> String {
    match hour_now() {
        5..=11 => format!("Good morning, I'm {name}"),
        12..=16 => format!("Good afternoon, I'm {name}"),
        17..=21 => format!("Good evening, I'm {name}"),
        _ => format!("Still up? I'm {name}"),
    }
}

/// True when an assistant message is just one emoji (or a compound emoji with
/// skin-tone/ZWJ/variation selectors). Those render as a tapback reaction on
/// the user's message instead of a full reply bubble.
fn is_emoji_reaction(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 12 {
        return false;
    }
    let mut has_emoji = false;
    let mut others = 0usize;
    for c in t.chars() {
        let cp = c as u32;
        let modifier = cp == 0xFE0F
            || cp == 0xFE0E
            || cp == 0x20E3
            || cp == 0x200D
            || (0x1F3FB..=0x1F3FF).contains(&cp);
        let emoji = (0x1F000..=0x1FAFF).contains(&cp)
            || (0x2600..=0x27BF).contains(&cp)
            || (0x2B00..=0x2BFF).contains(&cp)
            || (0x2190..=0x21FF).contains(&cp);
        if emoji {
            has_emoji = true;
        } else if modifier || c.is_whitespace() {
            // allowed as part of a compound emoji
        } else {
            others += 1;
        }
    }
    has_emoji && others == 0
}

fn field_label(text: &str, p: &Palette) -> Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink_faint)
        .child(text.to_string())
}

fn mote_btn<F>(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    primary: bool,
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
    let (bg, fg, border) = if primary {
        (p.ink, p.paper, p.ink)
    } else {
        (p.paper, p.ink, p.line)
    };
    let hover_bg = if primary { p.ink_soft } else { p.paper.blend(p.overlay_hover) };
    let mut el = div()
        .id(id)
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(34.))
        .px(px(13.))
        .rounded(px(9.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .whitespace_nowrap();
    if let Some(ic) = icon {
        el = el.child(widgets::icon(ic, fg, 14.));
    }
    el = el.child(label);
    if disabled {
        el.opacity(0.45).into_any_element()
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .active(move |s| s.opacity(0.9))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
            .into_any_element()
    }
}

/// Ghost square icon button used in the floating top-right chat controls.
fn ghost_icon_btn<F>(
    id: &'static str,
    icon: IconName,
    active: bool,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(px(8.))
        .when(active, |d| d.bg(p.overlay_hover))
        .cursor_pointer()
        .occlude()
        .hover(move |s| s.bg(p.overlay_hover))
        .active(move |s| s.opacity(0.8))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
        .child(widgets::icon(icon, if active { p.ink } else { p.ink_muted }, 17.))
        .into_any_element()
}

/// Compact icon button for a standing job row (run / pause / delete).
fn mini_icon_btn<F>(id: String, icon: IconName, p: &Palette, cx: &mut Context<Root>, f: F) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(26.))
        .rounded(px(7.))
        .cursor_pointer()
        .occlude()
        .hover(move |s| s.bg(p.overlay_hover))
        .active(move |s| s.opacity(0.75))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
        .child(widgets::icon(icon, p.ink_muted, 14.))
        .into_any_element()
}

/// Pulsing status dot for a running job or a mote that is working.
fn working_dot(color: Rgba, key: &'static str) -> AnyElement {
    div()
        .flex_none()
        .size(px(6.))
        .rounded_full()
        .bg(color)
        .with_animation(key, Animation::new(Duration::from_millis(1200)).repeat_synced().with_easing(|t| t), |d: Div, t| {
            d.opacity(0.4 + 0.6 * smooth_pulse(t))
        })
        .into_any_element()
}

/// Short human duration for a running job ("12s", "1m 05s", "2h 10m").
fn fmt_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// The current step of a running job, if it has reported one yet.
fn work_step_of<'a>(work: &'a [Value], task_id: &str) -> &'a str {
    work.iter()
        .find(|w| w.get("task_id").and_then(Value::as_str) == Some(task_id))
        .and_then(|w| w.get("step").and_then(Value::as_str))
        .map(str::trim)
        .unwrap_or("")
}

/// "3:42 PM" for a local epoch-ms timestamp.
fn chat_clock(ms: i64) -> String {
    use chrono::{Local, TimeZone, Timelike};
    match Local.timestamp_millis_opt(ms).single() {
        Some(dt) => {
            let h24 = dt.hour();
            let (h, ampm) = if h24 == 0 {
                (12, "AM")
            } else if h24 < 12 {
                (h24, "AM")
            } else if h24 == 12 {
                (12, "PM")
            } else {
                (h24 - 12, "PM")
            };
            format!("{h}:{:02} {ampm}", dt.minute())
        }
        None => String::new(),
    }
}

/// Centred separator above a message that starts a new day or follows a gap:
/// "Today 3:42 PM", "Yesterday 9:10 AM", "Mon Dec 15, 3:42 PM".
fn chat_time_separator(ts_ms: i64, prev_ms: Option<i64>) -> Option<String> {
    use chrono::{Datelike, Local, TimeZone};
    if ts_ms <= 0 {
        return None;
    }
    let dt = Local.timestamp_millis_opt(ts_ms).single()?;
    let need = match prev_ms {
        None => true,
        Some(prev) if prev <= 0 => true,
        Some(prev) => Local
            .timestamp_millis_opt(prev)
            .single()
            .is_none_or(|p| p.date_naive() != dt.date_naive() || (ts_ms - prev).abs() > 35 * 60 * 1000),
    };
    if !need {
        return None;
    }
    let today = Local::now().date_naive();
    let clock = chat_clock(ts_ms);
    let label = if dt.date_naive() == today {
        format!("Today {clock}")
    } else if Some(dt.date_naive()) == today.pred_opt() {
        format!("Yesterday {clock}")
    } else if dt.year() == today.year() {
        format!("{} {}, {clock}", dt.format("%a %b"), dt.day())
    } else {
        format!("{} {}, {} {clock}", dt.format("%b"), dt.day(), dt.year())
    };
    Some(label)
}

/// "A", "A & B", "A, B & C"
fn join_names(names: &[String]) -> String {
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{} & {}", names[0], names[1]),
        n => format!("{}, {} & {}", names[..n - 2].join(", "), names[n - 2], names[n - 1]),
    }
}

/// Splits text into lines of tokens: `(text, is_mention)`. `@Name` spans for any
/// of `names` (longest names first) become mention tokens; everything else is
/// whitespace-separated words.
fn mention_tokens(text: &str, names: &[String]) -> Vec<Vec<(String, bool)>> {
    let mut sorted: Vec<&String> = names.iter().filter(|n| !n.trim().is_empty()).collect();
    sorted.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let selected: Vec<String> = sorted.into_iter().map(|n| n.trim().to_lowercase()).collect();
    let mut lines: Vec<Vec<(String, bool)>> = Vec::new();
    for line in text.split('\n') {
        let mut tokens: Vec<(String, bool)> = Vec::new();
        let lower = line.to_lowercase();
        let same_len = lower.len() == line.len();
        let mut plain = String::new();
        let flush_plain = |plain: &mut String, tokens: &mut Vec<(String, bool)>| {
            for word in plain.split_whitespace() {
                tokens.push((word.to_string(), false));
            }
            plain.clear();
        };
        if same_len && !selected.is_empty() {
            let mut i = 0usize;
            while i < line.len() {
                if line.as_bytes()[i] == b'@' {
                    let mut matched: Option<usize> = None;
                    for n in &selected {
                        if lower[i + 1..].starts_with(n.as_str()) {
                            let end = i + 1 + n.len();
                            let boundary = lower[end..]
                                .chars()
                                .next()
                                .is_none_or(|c| !c.is_alphanumeric());
                            if boundary {
                                matched = Some(end);
                                break;
                            }
                        }
                    }
                    if let Some(end) = matched {
                        flush_plain(&mut plain, &mut tokens);
                        tokens.push((line[i..end].to_string(), true));
                        i = end;
                        continue;
                    }
                }
                let ch = line[i..].chars().next().unwrap();
                plain.push(ch);
                i += ch.len_utf8();
            }
        } else {
            plain.push_str(line);
        }
        flush_plain(&mut plain, &mut tokens);
        lines.push(tokens);
    }
    lines
}

fn has_mention(text: &str, names: &[String]) -> bool {
    !names.is_empty() && mention_tokens(text, names).iter().any(|l| l.iter().any(|(_, m)| *m))
}

/// Renders plain text with `@Name` mentions as Discord-style highlight pills,
/// keeping word wrapping and paragraph breaks. `dark_bubble` is true on the
/// user's blue bubble (white translucent pill, white text).
fn mention_pill_text(text: &str, names: &[String], dark_bubble: bool, p: &Palette) -> AnyElement {
    let lines = mention_tokens(text, names);
    let text_color = if dark_bubble { rgb(0xffffff) } else { p.ink };
    let pill_fg = if dark_bubble {
        rgb(0xffffff)
    } else if p.is_dark {
        rgb(0x8ab4ff)
    } else {
        rgb(0x2563eb)
    };
    let mut pill_bg: Hsla = if dark_bubble {
        rgb(0xffffff).into()
    } else if p.is_dark {
        rgb(0x5865f2).into()
    } else {
        rgb(0x3b82f6).into()
    };
    pill_bg.a = if dark_bubble {
        0.24
    } else if p.is_dark {
        0.32
    } else {
        0.16
    };
    let mut col = div().flex().flex_col().w_full().gap(px(3.));
    for tokens in lines {
        if tokens.is_empty() {
            col = col.child(div().h(px(10.)));
            continue;
        }
        let mut row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .w_full();
        for (tok, is_mention) in tokens {
            if is_mention {
                row = row.child(
                    div()
                        .flex_none()
                        .rounded(px(6.))
                        .px(px(5.))
                        .py(px(1.))
                        .bg(pill_bg)
                        .text_size(px(15.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pill_fg)
                        .child(tok),
                );
            } else {
                row = row.child(
                    div()
                        .text_size(px(15.))
                        .line_height(px(23.))
                        .text_color(text_color)
                        .child(tok),
                );
            }
        }
        col = col.child(row);
    }
    col.into_any_element()
}

/// Wraps an assistant bubble; with a party sender it adds that mote's face and
/// name beside the bubble, like a group text message.
fn assistant_bubble_row(
    bubble: AnyElement,
    sender: Option<(String, String)>,
    gap_top: f32,
    p: &Palette,
) -> AnyElement {
    match sender {
        None => div()
            .w_full()
            .flex()
            .justify_start()
            .pt(px(gap_top))
            .child(bubble)
            .into_any_element(),
        Some((name, look)) => div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .justify_start()
            .gap(px(8.))
            .pt(px(gap_top))
            .child(div().flex_none().child(mote_face_glyph(&look, 26.0, false)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(3.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .pl(px(4.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink_muted)
                            .child(name),
                    )
                    .child(bubble),
            )
            .into_any_element(),
    }
}

fn menu_row<F>(
    id: &'static str,
    icon: IconName,
    label: impl Into<SharedString>,
    danger: bool,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    let label: SharedString = label.into();
    let fg = if danger { p.error } else { p.ink };
    let icon_fg = if danger { p.error } else { p.ink_muted };
    let hover = if danger {
        with_opacity(p.error, 0.10)
    } else {
        p.overlay_hover
    };
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(9.))
        .w_full()
        .h(px(34.))
        .px(px(10.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .text_color(fg)
        .cursor_pointer()
        .occlude()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
        .child(widgets::icon(icon, icon_fg, 14.))
        .child(div().flex_1().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child(label))
        .into_any_element()
}

impl Root {
    /// Window-level three-dot "Mote menu" (like a contact/iMessage menu):
    /// edit mote, pause/resume, message, delete.
    pub(crate) fn mote_menu_overlay(
        &self,
        pane_left: f32,
        seam: f32,
        pane_w: f32,
        p: &Palette,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        let p = *p;
        let mote = self.current_mote().unwrap_or(Value::Null);
        let name = mote.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
        let look = mote.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
        let paused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
        let working = mote.get("working").and_then(Value::as_bool).unwrap_or(false);
        let backdrop = div()
            .id("mote_menu_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                    this.mote_menu_open = false;
                    cx.notify();
                }),
            );
        let header = div()
            .id("mote_menu_header")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .px(px(8.))
            .py(px(8.))
            .rounded(px(10.))
            .cursor_pointer()
            .occlude()
            .hover(move |s| s.bg(p.overlay_hover))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_menu_open = false;
                this.mote_profile_open = true;
                cx.notify();
            }))
            .child(mote_face_animated("menu", &look, 32.0, paused, MoteMood::Calm))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(5.))
                                    .rounded_full()
                                    .bg(if paused {
                                        p.ink_faint
                                    } else if working {
                                        rgb(0x0a84ff)
                                    } else {
                                        rgb(0x34c759)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.ink_muted)
                                    .child(if paused {
                                        "Paused"
                                    } else if working {
                                        "Working"
                                    } else {
                                        "Active"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(10.5))
                            .text_color(p.ink_faint)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(look_tagline(&look)),
                    ),
            )
            .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 14.));

        // Party mode: the header shows the party (members + name) and opens the
        // party editor; the switcher lists every mote and party.
        let is_party = self.current_party().is_some();
        let header: AnyElement = if let Some(party) = self.current_party() {
            let pname = party.get("name").and_then(Value::as_str).unwrap_or("Party").to_string();
            let members = party.get("members").and_then(Value::as_array).cloned().unwrap_or_default();
            let active_n = members.iter().filter(|m| !m.get("paused").and_then(Value::as_bool).unwrap_or(false)).count();
            let pworking = party.get("working").and_then(Value::as_bool).unwrap_or(false);
            let mut faces = div().flex().flex_row().items_center().w(px(46.));
            for (mi, m) in members.iter().take(3).enumerate() {
                let ml = m.get("look").and_then(Value::as_str).unwrap_or("aurora");
                faces = faces.child(
                    div()
                        .when(mi > 0, |d| d.ml(px(-11.)))
                        .child(mote_face_glyph(ml, 30.0, false)),
                );
            }
            div()
                .id("mote_menu_header_party")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .w_full()
                .px(px(8.))
                .py(px(8.))
                .rounded(px(10.))
                .cursor_pointer()
                .occlude()
                .hover(move |s| s.bg(p.overlay_hover))
                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                    this.mote_menu_open = false;
                    this.mote_party_edit(cx);
                }))
                .child(faces)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(1.))
                        .child(
                            div()
                                .w_full()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(pname),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.ink_muted)
                                .child(format!(
                                    "Party · {} of {} awake{}",
                                    active_n,
                                    members.len(),
                                    if pworking { " · working" } else { "" }
                                )),
                        )
                        .child(
                            div()
                                .w_full()
                                .text_size(px(10.5))
                                .text_color(p.ink_faint)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child("@mention a mote to ask just them"),
                        ),
                )
                .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 14.))
                .into_any_element()
        } else {
            header.into_any_element()
        };

        // Switcher: every mote and party, with the active one highlighted.
        let mut rows = div().flex().flex_col().w_full().gap(px(1.));
        let parties = self
            .motes
            .get("parties")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for party in &parties {
            let pid = s(party, "id");
            let pname = party.get("name").and_then(Value::as_str).unwrap_or("Party").to_string();
            let members = party.get("members").and_then(Value::as_array).cloned().unwrap_or_default();
            let active = self.party_selected.as_deref() == Some(pid.as_str());
            let mut faces = div().flex().flex_row().items_center().w(px(26.));
            for (mi, m) in members.iter().take(2).enumerate() {
                let ml = m.get("look").and_then(Value::as_str).unwrap_or("aurora");
                faces = faces.child(
                    div()
                        .when(mi > 0, |d| d.ml(px(-7.)))
                        .child(mote_face_glyph(ml, 18.0, false)),
                );
            }
            let pid_click = pid.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("mote_switch_party_{pid}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .w_full()
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .when(active, |d| d.bg(p.overlay_selected))
                    .cursor_pointer()
                    .occlude()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.mote_choose_party(pid_click.clone(), cx);
                    }))
                    .child(faces)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.5))
                            .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(pname),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(10.))
                            .text_color(p.ink_faint)
                            .child(format!("{} motes", members.len())),
                    ),
            );
        }
        let motes_list = self.motes.get("motes").and_then(Value::as_array).cloned().unwrap_or_default();
        for mote in &motes_list {
            let mid = s(mote, "id");
            let mname = mote.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
            let ml = mote.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
            let mpaused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
            let active = self.party_selected.is_none() && self.mote_selected.as_deref() == Some(mid.as_str());
            let mid_click = mid.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("mote_switch_mote_{mid}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .w_full()
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .when(active, |d| d.bg(p.overlay_selected))
                    .cursor_pointer()
                    .occlude()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.mote_choose_mote(mid_click.clone(), cx);
                    }))
                    .child(div().flex().flex_none().w(px(26.)).justify_center().child(mote_face_glyph(&ml, 18.0, mpaused)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.5))
                            .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(mname),
                    )
                    .when(mpaused, |d| {
                        d.child(div().flex_none().text_size(px(10.)).text_color(p.ink_faint).child("paused"))
                    }),
            );
        }
        let switcher = rows.into_any_element();

        // Dropdown anchored straight under the right-side ellipsis trigger:
        // controls are 3 × 32px + 2 × 2px gaps, right inset 14px, so the
        // ellipsis button's right edge sits 82px in from the pane's right edge.
        let (menu_bg, menu_border) = if p.is_dark {
            (rgb(0x242428), rgb(0x3a3a40))
        } else {
            (rgb(0xffffff), p.line)
        };
        let panel = div()
            .id("mote_menu_panel")
            .absolute()
            .left(px((pane_left + pane_w - 82.0 - 252.0).max(pane_left + 12.0)))
            .top(px(seam + 46.0))
            .w(px(252.))
            .max_h(relative(0.84))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(6.))
            .rounded(px(14.))
            .border_1()
            .border_color(menu_border)
            .bg(menu_bg)
            .shadow_lg()
            .occlude()
            .with_animation(
                "mote_menu_in",
                Animation::new(Duration::from_millis(160)).with_easing(crate::ui::views::ease_smooth),
                |d: Stateful<Div>, t| d.opacity(t),
            )
            .child(header)
            .child(div().flex_none().w_full().h(px(1.)).bg(p.line_soft).my(px(4.)))
            .child(
                div()
                    .px(px(8.))
                    .pb(px(3.))
                    .text_size(px(10.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink_faint)
                    .child("MOTES & PARTIES"),
            )
            .child(switcher)
            .child(menu_row(
                "mote_menu_new_mote",
                IconName::Sparkles,
                "New mote…",
                false,
                &p,
                cx,
                |this, _window, cx| this.mote_create_new(cx),
            ))
            .child(menu_row(
                "mote_menu_new_party",
                IconName::Plus,
                "New party…",
                false,
                &p,
                cx,
                |this, _window, cx| this.mote_party_new(cx),
            ))
            .child(div().flex_none().w_full().h(px(1.)).bg(p.line_soft).my(px(4.)))
            .child(menu_row(
                "mote_menu_new_chat",
                IconName::SquarePen,
                "New chat",
                false,
                &p,
                cx,
                |this, window, cx| this.mote_new_chat(window, cx),
            ))
            .child(if is_party {
                menu_row(
                    "mote_menu_edit_party",
                    IconName::SlidersHorizontal,
                    "Edit party",
                    false,
                    &p,
                    cx,
                    |this, _window, cx| this.mote_party_edit(cx),
                )
            } else {
                menu_row(
                    "mote_menu_edit",
                    IconName::SlidersHorizontal,
                    "Edit mote",
                    false,
                    &p,
                    cx,
                    |this, _window, cx| {
                        this.mote_menu_open = false;
                        this.mote_profile_open = true;
                        cx.notify();
                    },
                )
            })
            .when(!is_party, |d| {
                d.child(menu_row(
                    "mote_menu_pause",
                    if paused { IconName::Play } else { IconName::Pause },
                    if paused { "Resume mote".to_string() } else { "Pause mote".to_string() },
                    false,
                    &p,
                    cx,
                    |this, _window, cx| this.mote_toggle_pause(cx),
                ))
            })
            .child(div().flex_none().w_full().h(px(1.)).bg(p.line_soft).my(px(4.)))
            .child(if is_party {
                menu_row(
                    "mote_menu_delete_party",
                    IconName::Trash,
                    "Delete party",
                    true,
                    &p,
                    cx,
                    |this, _window, cx| {
                        if let Some(pid) = this.party_selected.clone() {
                            this.mote_party_delete(pid, cx);
                        }
                    },
                )
            } else {
                menu_row(
                    "mote_menu_delete",
                    IconName::Trash,
                    "Delete mote",
                    true,
                    &p,
                    cx,
                    |this, _window, cx| this.mote_delete(cx),
                )
            });
        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .child(backdrop)
            .child(panel)
            .into_any_element()
    }

    /// Centered sheet to create or edit a mote party (group chat of motes).
    fn mote_party_overlay(&self, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
        let p = *p;
        let editing = self.party_editing_id.clone();
        let editing_party = editing.as_deref().and_then(|id| {
            self.motes
                .get("parties")
                .and_then(Value::as_array)
                .and_then(|arr| arr.iter().find(|q| q.get("id").and_then(Value::as_str) == Some(id)))
                .cloned()
        });
        let selected = &self.party_members_selected;
        let motes_list = self
            .motes
            .get("motes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let backdrop = div()
            .id("party_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .bg(black().opacity(0.46))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                    this.party_editor_open = false;
                    cx.notify();
                }),
            );

        let close_x = div()
            .id("party_close")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.8))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.party_editor_open = false;
                cx.notify();
            }))
            .child(widgets::icon(IconName::X, p.ink_muted, 16.));

        let title = if editing_party.is_some() { "Edit party" } else { "New party" };
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(11.))
            .w_full()
            .px(px(20.))
            .py(px(15.))
            .border_b_1()
            .border_color(p.line_soft)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .w(px(44.))
                    .child(mote_face_animated("party_head_a", "aurora", 32.0, false, MoteMood::Calm))
                    .child(
                        div()
                            .ml(px(-12.))
                            .child(mote_face_animated("party_head_b", "ember", 26.0, false, MoteMood::Calm)),
                    ),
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
                            .text_size(px(15.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.ink_muted)
                            .child("A group chat where several motes answer together."),
                    ),
            )
            .child(close_x);

        let name_shell = div()
            .w_full()
            .flex()
            .items_center()
            .rounded(px(11.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden()
            .child(
                Input::new(&self.party_name_input)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .cleanable(false)
                    .h(px(38.)),
            );

        // Member picker: tap motes to include them (2 to 5).
        let mut picker = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden();
        for (i, m) in motes_list.iter().enumerate() {
            let mid = s(m, "id");
            let mname = m.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
            let ml = m.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
            let mpaused = m.get("paused").and_then(Value::as_bool).unwrap_or(false);
            let focus = m.get("instructions").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let is_sel = selected.iter().any(|x| *x == mid);
            let mid_click = mid.clone();
            picker = picker.child(
                div()
                    .id(SharedString::from(format!("party_pick_{mid}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .px(px(12.))
                    .py(px(9.))
                    .when(i > 0, |d| d.border_t_1().border_color(p.line_soft))
                    .when(is_sel, |d| d.bg(p.overlay_selected))
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.mote_party_toggle_member(mid_click.clone(), cx);
                    }))
                    .child(mote_face_glyph(&ml, 26.0, mpaused))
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
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .child(mname),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.ink_muted)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(if mpaused {
                                        "Paused".to_string()
                                    } else if focus.is_empty() {
                                        look_tagline(&ml).to_string()
                                    } else {
                                        focus
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(20.))
                            .rounded_full()
                            .border_1()
                            .border_color(if is_sel { p.ink } else { p.line_strong })
                            .bg(if is_sel { p.ink } else { p.paper })
                            .when(is_sel, |d| d.child(widgets::icon(IconName::Check, p.paper, 12.))),
                    ),
            );
        }

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .px(px(20.))
            .py(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(field_label("PARTY NAME", &p))
                    .child(name_shell),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(5.))
                            .child(field_label("MEMBERS", &p))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.ink_faint)
                                    .child(format!("{} of 5 picked · at least 2", selected.len())),
                            ),
                    )
                    .child(picker)
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.ink_muted)
                            .child(if motes_list.len() < 2 {
                                "Parties need at least 2 motes. Create another mote first, then come back here."
                            } else {
                                "Everyone awake answers each message in turn. Put @Name in a message to ask only that mote; @all asks everyone."
                            }),
                    ),
            );
        if motes_list.len() < 2 {
            body = body.child(
                div()
                    .id("party_add_mote")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .self_start()
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper)
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.mote_create_new(cx)))
                    .child(widgets::icon(IconName::Plus, p.ink, 14.))
                    .child("New mote…"),
            );
        }

        let save_label = if self.party_saving {
            "Saving…"
        } else if editing_party.is_some() {
            "Save party"
        } else {
            "Create party"
        };
        let save_btn = mote_btn(
            "party_save",
            Some(IconName::Check),
            save_label,
            true,
            self.party_saving,
            &p,
            cx,
            |this, _window, cx| this.mote_party_save(cx),
        );
        let mut footer_left = div().flex().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.));
        if let Some(err) = &self.party_error {
            footer_left = footer_left.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.error)
                    .child(err.clone()),
            );
        } else {
            footer_left = footer_left.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.ink_faint)
                    .child("Parties stay on this device."),
            );
        }
        if let Some(pid) = editing.clone() {
            footer_left = footer_left.child(
                div()
                    .id("party_delete")
                    .mt(px(2.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .w(px(110.))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.error)
                    .hover(move |s| s.opacity(0.78))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.mote_party_delete(pid.clone(), cx);
                    }))
                    .child(widgets::icon(IconName::Trash, p.error, 12.))
                    .child("Delete party"),
            );
        }
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .w_full()
            .px(px(20.))
            .py(px(13.))
            .border_t_1()
            .border_color(p.line_soft)
            .child(footer_left)
            .child(save_btn);

        let panel = div()
            .id("party_panel")
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(520.))
            .max_h(relative(0.86))
            .rounded(px(22.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .with_animation(
                "party_sheet_in",
                Animation::new(Duration::from_millis(180)).with_easing(crate::ui::views::ease_smooth),
                |d: Stateful<Div>, t| d.opacity(t),
            )
            .child(header)
            .child(
                div()
                    .id("party_scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(footer);

        div()
            .id("party_sheet")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(24.))
            .py(px(24.))
            .child(backdrop)
            .child(panel)
            .into_any_element()
    }

    /// Centered "Edit mote" sheet: profile header, name, look tiles, focus and activity.
    fn mote_profile_overlay(&self, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
        let p = *p;
        let mote = self.current_mote().unwrap_or(Value::Null);
        let name = mote.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
        let look = mote.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
        let paused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
        let activity: Vec<Value> = mote
            .get("activity")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let jobs: Vec<Value> = mote
            .get("jobs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let working = mote.get("working").and_then(Value::as_bool).unwrap_or(false);
        let work: Vec<Value> = mote.get("work").and_then(Value::as_array).cloned().unwrap_or_default();
        let backdrop = div()
            .id("mote_profile_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .bg(black().opacity(0.46))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                    this.mote_profile_open = false;
                    cx.notify();
                }),
            );

        let close_x = div()
            .id("mote_profile_close")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.8))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_profile_open = false;
                cx.notify();
            }))
            .child(widgets::icon(IconName::X, p.ink_muted, 16.));

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(11.))
            .w_full()
            .px(px(20.))
            .py(px(15.))
            .border_b_1()
            .border_color(p.line_soft)
            .child(mote_face_animated("profile_head", &look, 38.0, paused, MoteMood::Calm))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(15.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("Edit mote"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.ink_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(format!(
                                "{name} · {}",
                                if paused {
                                    "Paused"
                                } else if working {
                                    "Working"
                                } else {
                                    "Active"
                                }
                            )),
                    ),
            )
            .child(close_x);

        let input_shell = |child: AnyElement| -> Div {
            div()
                .w_full()
                .flex()
                .items_center()
                .rounded(px(11.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .overflow_hidden()
                .child(child)
        };
        let name_shell = input_shell(
            Input::new(&self.mote_name_input)
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .cleanable(false)
                .h(px(38.))
                .into_any_element(),
        );
        let focus_shell = div()
            .w_full()
            .rounded(px(11.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .p(px(8.))
            .overflow_hidden()
            .child(
                Textarea::new(&self.mote_focus_input)
                    .appearance(false)
                    .bordered(false)
                    .w_full(),
            );

        let looks_list: Vec<(String, String)> = self
            .motes
            .get("looks")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|l| {
                        Some((
                            l.get("id").and_then(Value::as_str)?.to_string(),
                            l.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
                        ))
                    })
                    .collect()
            })
            .filter(|v: &Vec<(String, String)>| !v.is_empty())
            .unwrap_or_else(|| {
                DEFAULT_LOOKS
                    .iter()
                    .map(|(id, label)| (id.to_string(), label.to_string()))
                    .collect()
            });
        let mut swatches = div().flex().flex_row().flex_wrap().items_center().gap(px(8.)).w_full();
        for (lid, label) in looks_list {
            let selected = lid == look;
            let lid_click = lid.clone();
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("mote_look_{lid}")))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(5.))
                    .w(px(62.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if selected { p.ink } else { p.line })
                    .bg(if selected { p.overlay_selected } else { p.paper })
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .active(move |s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.mote_set_look(&lid_click, cx);
                    }))
                    .child(mote_face_glyph(&lid, 28.0, false))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(if selected { p.ink } else { p.ink_muted })
                            .child(label),
                    ),
            );
        }

        // Standing jobs: what this mote does for the user on its own. Each row
        // can run now, pause/resume, or be removed; the result line is the
        // headline of the job's latest report.
        let mut jobs_list = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden();
        if jobs.is_empty() {
            jobs_list = jobs_list.child(
                div()
                    .px(px(12.))
                    .py(px(11.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.ink_muted)
                            .child(format!("No standing jobs yet — ask {name} to watch something or check on a schedule.")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.ink_faint)
                            .child(format!("Try: “Brief me every morning at 8.” or “Tell me when this page changes.”")),
                    ),
            );
        } else {
            for (i, j) in jobs.iter().take(8).enumerate() {
                let jid = j.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let jtitle = j.get("title").and_then(Value::as_str).unwrap_or("Standing job").to_string();
                let jsched = j.get("schedule").and_then(Value::as_str).unwrap_or("").to_string();
                let enabled = j.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let running = j.get("running").and_then(Value::as_bool).unwrap_or(false);
                let latest_title = j
                    .get("latest")
                    .and_then(|l| l.get("title"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let jstep = work_step_of(&work, &jid).to_string();
                let meta = if running {
                    if jstep.is_empty() {
                        format!("{jsched} · working on it…")
                    } else {
                        format!("{jsched} · {jstep}")
                    }
                } else if !enabled {
                    format!("Paused · {jsched}")
                } else if let Some(lt) = &latest_title {
                    format!("{jsched} · latest: {lt}")
                } else {
                    format!("{jsched} · hasn’t run yet")
                };
                let dot = if running {
                    working_dot(rgb(0x0a84ff), "mote_job_row_dot")
                } else if enabled {
                    div().flex_none().size(px(6.)).rounded_full().bg(rgb(0x34c759)).into_any_element()
                } else {
                    div().flex_none().size(px(6.)).rounded_full().bg(p.ink_faint).into_any_element()
                };
                let mut actions = div().flex().flex_none().flex_row().items_center().gap(px(1.));
                if enabled && !running && !jid.is_empty() {
                    let (k, en) = (jid.clone(), enabled);
                    actions = actions.child(mini_icon_btn(
                        format!("mote_job_run_{i}"),
                        IconName::Play,
                        &p,
                        cx,
                        move |this, _w, cx| this.mote_job_action(k.clone(), "run", en, cx),
                    ));
                }
                if !jid.is_empty() {
                    let (k, en) = (jid.clone(), enabled);
                    actions = actions.child(mini_icon_btn(
                        format!("mote_job_toggle_{i}"),
                        if enabled { IconName::Pause } else { IconName::CircleCheck },
                        &p,
                        cx,
                        move |this, _w, cx| this.mote_job_action(k.clone(), "toggle", en, cx),
                    ));
                    let k = jid.clone();
                    actions = actions.child(mini_icon_btn(
                        format!("mote_job_del_{i}"),
                        IconName::Trash,
                        &p,
                        cx,
                        move |this, _w, cx| this.mote_job_action(k.clone(), "delete", true, cx),
                    ));
                }
                jobs_list = jobs_list.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.))
                        .px(px(12.))
                        .py(px(8.))
                        .when(i > 0, |d| d.border_t_1().border_color(p.line_soft))
                        .child(dot)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if enabled { p.ink } else { p.ink_muted })
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(jtitle),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .line_height(px(15.))
                                        .text_color(p.ink_muted)
                                        .line_clamp(1)
                                        .child(meta),
                                ),
                        )
                        .when(!jid.is_empty(), |d| d.child(actions)),
                );
            }
        }

        let mut act_list = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden();
        if activity.is_empty() {
            act_list = act_list.child(
                div()
                    .px(px(12.))
                    .py(px(12.))
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .child("Nothing yet — send a message to get started."),
            );
        }
        for (i, a) in activity.iter().take(8).enumerate() {
            let title = a.get("title").and_then(Value::as_str).unwrap_or("Activity").to_string();
            let detail = a.get("detail").and_then(Value::as_str).unwrap_or("").to_string();
            let at_i64 = a.get("created_at").and_then(Value::as_i64).unwrap_or(0);
            let status = a.get("status").and_then(Value::as_str).unwrap_or("idle");
            let chat_id = a.get("chat_id").and_then(Value::as_str).unwrap_or("").to_string();
            let dot_color = match status {
                "error" => p.error,
                "done" => rgb(0x34c759),
                "working" => {
                    if p.is_dark {
                        rgb(0x64d2ff)
                    } else {
                        rgb(0x0a84ff)
                    }
                }
                _ => p.ink_faint,
            };
            let dot = if status == "working" {
                working_dot(dot_color, "mote_act_dot")
            } else {
                div().mt(px(5.)).flex_none().size(px(6.)).rounded_full().bg(dot_color).into_any_element()
            };
            let mut row = div()
                .id(SharedString::from(format!("mote_act_row_{i}")))
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(9.))
                .px(px(12.))
                .py(px(9.))
                .when(i > 0, |d| d.border_t_1().border_color(p.line_soft));
            if !chat_id.is_empty() {
                let chat_click = chat_id.clone();
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                        this.mote_profile_open = false;
                        this.open_chat(&chat_click, window, cx);
                    }));
            }
            act_list = act_list.child(
                row.child(dot)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(1.))
                            .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(title))
                            .when(!detail.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(17.))
                                        .text_color(if status == "error" { p.error } else { p.ink_muted })
                                        .line_clamp(2)
                                        .child(detail),
                                )
                            }),
                    )
                    .when(at_i64 > 0, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(10.5))
                                .text_color(p.ink_faint)
                                .child(rel_time(at_i64)),
                        )
                    })
                    .when(!chat_id.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .mt(px(1.))
                                .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 12.)),
                        )
                    }),
            );
        }

        let vibe_status = if paused {
            "Napping right now — wake me from the menu.".to_string()
        } else if working {
            let w0 = work.first();
            let wt = w0.and_then(|w| w.get("title")).and_then(Value::as_str).unwrap_or("a job");
            let ws = w0.and_then(|w| w.get("step")).and_then(Value::as_str).map(str::trim).unwrap_or("");
            let we = w0.and_then(|w| w.get("elapsed_secs")).and_then(Value::as_u64).unwrap_or(0);
            if ws.is_empty() {
                format!("Working on “{wt}” · {}", fmt_elapsed(we))
            } else {
                format!("{ws} · “{wt}” · {}", fmt_elapsed(we))
            }
        } else if self.active_chat_streaming() {
            "Thinking about your message…".to_string()
        } else {
            let on = jobs.iter().filter(|j| j.get("enabled").and_then(Value::as_bool).unwrap_or(true)).count();
            if on > 0 {
                format!(
                    "{} · {on} standing job{} on watch.",
                    look_label(&look),
                    if on == 1 { "" } else { "s" }
                )
            } else {
                format!("{} · Ready whenever you are.", look_label(&look))
            }
        };
        let vibe_card = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.line_soft)
            .bg(p.paper)
            .child(mote_face_animated(
                "profile",
                &look,
                48.0,
                paused,
                if working && !paused { MoteMood::Thinking } else { MoteMood::Calm },
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(look_tagline(&look)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.ink_muted)
                            .child(vibe_status),
                    ),
            );

        let body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .px(px(20.))
            .py(px(16.))
            .child(vibe_card)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(field_label("NAME", &p))
                    .child(name_shell),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .w_full()
                    .child(field_label("LOOK", &p))
                    .child(swatches),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(field_label("FOCUS · STANDING INSTRUCTIONS", &p))
                    .child(focus_shell),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(5.))
                            .child(field_label("JOBS · STANDING WORK", &p))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.ink_faint)
                                    .child(jobs.len().to_string()),
                            ),
                    )
                    .child(jobs_list),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(5.))
                            .child(field_label("ACTIVITY", &p))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.ink_faint)
                                    .child(activity.len().to_string()),
                            ),
                    )
                    .child(act_list),
            );

        let save_btn = mote_btn(
            "mote_save",
            Some(IconName::Check),
            if self.mote_saving { "Saving…" } else { "Save changes" },
            true,
            self.mote_saving,
            &p,
            cx,
            |this, _window, cx| this.mote_save(cx),
        );
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .w_full()
            .px(px(20.))
            .py(px(13.))
            .border_t_1()
            .border_color(p.line_soft)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(11.))
                    .text_color(if self.mote_error.is_some() { p.error } else { p.ink_faint })
                    .child(
                        self.mote_error
                            .clone()
                            .unwrap_or_else(|| "Changes save to this device.".to_string()),
                    ),
            )
            .child(save_btn);

        let panel = div()
            .id("mote_profile_panel")
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(540.))
            .max_h(relative(0.86))
            .rounded(px(22.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .with_animation(
                "mote_profile_in",
                Animation::new(Duration::from_millis(180)).with_easing(crate::ui::views::ease_smooth),
                |d: Stateful<Div>, t| d.opacity(t),
            )
            .child(header)
            .child(
                div()
                    .id("mote_profile_scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(footer);

        div()
            .id("mote_profile_sheet")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(24.))
            .py(px(24.))
            .child(backdrop)
            .child(panel)
            .into_any_element()
    }

    pub(crate) fn render_motes(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // Party (group chat) mode: the page shows the selected party instead of
        // a single mote. `look` etc. fall back to the first member for the chrome.
        let party = self.current_party();
        let is_party = party.is_some();
        let party_members: Vec<Value> = party
            .as_ref()
            .and_then(|q| q.get("members"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mote = self.current_mote().unwrap_or(Value::Null);
        let party_look = party_members
            .first()
            .and_then(|m| m.get("look"))
            .and_then(Value::as_str)
            .unwrap_or("aurora")
            .to_string();
        let name = if let Some(q) = &party {
            q.get("name").and_then(Value::as_str).unwrap_or("Party").to_string()
        } else {
            mote.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string()
        };
        let look = if is_party {
            party_look
        } else {
            mote.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string()
        };
        let focus = if is_party {
            String::new()
        } else {
            mote.get("instructions").and_then(Value::as_str).unwrap_or("").trim().to_string()
        };
        let paused = if is_party {
            false
        } else {
            mote.get("paused").and_then(Value::as_bool).unwrap_or(false)
        };
        let jobs: Vec<Value> = if is_party {
            Vec::new()
        } else {
            mote.get("jobs").and_then(Value::as_array).cloned().unwrap_or_default()
        };
        let updates: Vec<Value> = if is_party {
            Vec::new()
        } else {
            mote.get("updates").and_then(Value::as_array).cloned().unwrap_or_default()
        };
        let working = if is_party {
            party
                .as_ref()
                .and_then(|q| q.get("working"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
        } else {
            mote.get("working").and_then(Value::as_bool).unwrap_or(false)
        };
        let work: Vec<Value> = if is_party {
            Vec::new()
        } else {
            mote.get("work").and_then(Value::as_array).cloned().unwrap_or_default()
        };
        let (_, _, glow) = look_colors(&look, paused);
        // Names that render as @mention pills in party chats (plus @all).
        let mention_names: Vec<String> = if is_party {
            party_members
                .iter()
                .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
                .chain(["all".to_string(), "everyone".to_string()])
                .collect()
        } else {
            Vec::new()
        };
        let menu_open = self.mote_menu_open;
        let profile_open = self.mote_profile_open;
        let party_editor_open = self.party_editor_open;

        let chat_key = self
            .active_chat_id
            .as_deref()
            .map(|id| self.resolve_chat_key(id));
        let chat = chat_key.as_deref().and_then(|k| self.chats.get(k));
        let chat_loading = chat.is_some_and(|c| c.loading && c.messages.is_empty());
        // Messages the user sent while the mote was still replying and that the
        // live run has accepted as a steer but not consumed yet.
        let queued_items: Vec<Value> = chat.map(|c| c.queued.clone()).unwrap_or_default();
        // (index in chat.messages, role, text, reveal_ready, streaming, created_at).
        // The original index is kept so artifact keys match the Chat view's.
        let messages: Vec<(usize, Role, String, bool, bool, i64)> = chat
            .map(|c| {
                c.messages
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.role != Role::System)
                    .map(|(mi, m)| {
                        let reveal_ready = m
                            .stream_started
                            .map(|t| t.elapsed().as_millis() as u64 >= crate::app::THINKING_REVEAL_MS)
                            .unwrap_or(true);
                        (mi, m.role, m.text.clone(), reveal_ready, m.streaming, m.created_at)
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Party replies are tagged with the speaking mote's id; resolve it to
        // the mote's current name + look for the group-chat bubbles.
        let speaker_map: std::collections::HashMap<usize, Value> = chat
            .map(|c| {
                c.messages
                    .iter()
                    .enumerate()
                    .filter_map(|(i, m)| {
                        let sid = m.speaker.as_deref().map(str::trim).filter(|x| !x.is_empty())?;
                        let found = self
                            .motes
                            .get("motes")
                            .and_then(Value::as_array)
                            .and_then(|arr| arr.iter().find(|x| x.get("id").and_then(Value::as_str) == Some(sid)))
                            .cloned()
                            .unwrap_or_else(|| json!({ "id": sid, "name": sid, "look": "aurora" }));
                        Some((i, found))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_messages = !messages.is_empty();
        // Sub-agents per message (the Motes view shows the same live board as Chat).
        let subs_map: std::collections::HashMap<usize, Vec<UiSubagent>> = chat
            .map(|c| {
                c.messages
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| !m.subagents.is_empty())
                    .map(|(i, m)| (i, m.subagents.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let streaming_here = chat_key.as_deref().is_some_and(|k| self.is_chat_streaming(k));
        let has_text = !self.mote_message_input.read(cx).value().trim().is_empty();
        let last_assistant_has_text = messages
            .iter()
            .rev()
            .find(|(_, r, _, _, _, _)| *r == Role::Assistant)
            .map(|(_, _, t, _, _, _)| !t.trim().is_empty())
            .unwrap_or(false);
        // One expression for the whole page: the floating chip, the big empty
        // state face and the profile sheet all react to what's happening.
        let page_mood = if paused {
            MoteMood::Sleepy
        } else if streaming_here {
            if last_assistant_has_text {
                MoteMood::Chatty
            } else {
                MoteMood::Thinking
            }
        } else if working {
            // A background job is running: the face looks busy and thinking.
            MoteMood::Thinking
        } else if has_text {
            MoteMood::Curious
        } else {
            MoteMood::Calm
        };
        let imsg_blue = rgb(0x0a84ff);
        let is_dark = p.is_dark;
        let assistant_bg = if is_dark { rgb(0x222225) } else { rgb(0xffffff) };
        let pill_bg = if is_dark { rgb(0x2a2a2e) } else { rgb(0xffffff) };
        let pill_border = if is_dark { rgb(0x35353a) } else { p.line };

        // --- Conversation: full-bleed centered thread, no header bar ---
        let mut inner = div().w_full().max_w(px(700.)).flex().flex_col().gap(px(2.));

        // Latest reports from this mote's standing jobs, shown at the top of
        // the thread like incoming messages from the mote.
        if !updates.is_empty() && !paused {
            let mut feed = div().w_full().flex().flex_col().gap(px(8.)).pb(px(14.));
            feed = feed.child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink_faint)
                            .child("FROM YOUR STANDING JOBS"),
                    ),
            );
            let take_n = if has_messages { 2 } else { 3 };
            for (i, u) in updates.iter().take(take_n).enumerate() {
                let utitle = u.get("title").and_then(Value::as_str).unwrap_or("Update").to_string();
                let ubody = u.get("body").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let uchat = u.get("chat_id").and_then(Value::as_str).unwrap_or("").to_string();
                let uat = u.get("created_at").and_then(Value::as_i64).unwrap_or(0);
                let ukind = u.get("kind").and_then(Value::as_str).unwrap_or("summary");
                let is_err = ukind == "error";
                let when = if uat > 0 { rel_time(uat) } else { "just now".to_string() };
                let mut head = div()
                    .id(SharedString::from(format!("mote_update_head_{i}")))
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.));
                if !uchat.is_empty() {
                    let chat_click = uchat.clone();
                    head = head
                        .cursor_pointer()
                        .hover(move |s| s.opacity(0.82))
                        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                            this.open_chat(&chat_click, window, cx);
                        }));
                }
                let face_key = format!("mote_update_face_{i}");
                head = head
                    .child(mote_face_animated(&face_key, &look, 22.0, paused, MoteMood::Calm))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink_muted)
                            .child(format!("{name} · {when}")),
                    )
                    .child(div().flex_1())
                    .when(!uchat.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(2.))
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink_muted)
                                .child("View run")
                                .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 12.)),
                        )
                    });
                let mut card = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .rounded(px(18.))
                    .border_1()
                    .border_color(if is_err { with_opacity(p.error, 0.4) } else { p.line_soft })
                    .bg(assistant_bg)
                    .px(px(16.))
                    .py(px(11.))
                    .child(head)
                    .child(
                        div()
                            .w_full()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if is_err { p.error } else { p.ink })
                            .whitespace_normal()
                            .child(utitle),
                    );
                if !ubody.is_empty() {
                    let prefix = format!("mote_update_md_{i}");
                    let up_key = format!(
                        "mote_update_{}",
                        u.get("id").and_then(Value::as_str).unwrap_or("")
                    );
                    let viewport_h = window.viewport_size().height.as_f32();
                    let layout = crate::ui::artifact::InlineArtifactLayout {
                        width: 640.0,
                        clip_top: 58.0,
                        clip_bottom: (viewport_h - 76.0).max(140.0),
                        allow_webview: false,
                    };
                    card = card.child(crate::ui::artifact::render_message_body(
                        self,
                        &up_key,
                        0,
                        false,
                        &ubody,
                        layout,
                        &p,
                        &prefix,
                        window,
                        cx,
                    ));
                }
                feed = feed.child(card);
            }
            inner = inner.child(feed);
        }

        if !has_messages {
            if chat_loading {
                inner = inner.items_center().justify_center().py(px(80.)).child(
                    div()
                        .text_size(px(13.))
                        .text_color(p.ink_muted)
                        .child("Loading conversation…"),
                );
            } else {
                let big_mood = if paused {
                    MoteMood::Sleepy
                } else if has_text {
                    MoteMood::Curious
                } else if working {
                    MoteMood::Thinking
                } else {
                    MoteMood::Calm
                };
                let greeting = if is_party {
                    name.clone()
                } else {
                    empty_state_heading(&name)
                };
                let blurb = if is_party {
                    let names: Vec<String> = party_members
                        .iter()
                        .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
                        .collect();
                    format!(
                        "Group text with {}. Say hi to everyone, or @mention a mote to ask just them.",
                        join_names(&names)
                    )
                } else if paused {
                    format!("{name} is napping right now. Wake me from the ⋯ menu and I'm all yours.")
                } else if !focus.is_empty() {
                    focus.clone()
                } else {
                    look_tagline(&look).to_string()
                };
                let face_el: AnyElement = if is_party {
                    let mut cluster = div().flex().flex_row().items_center().justify_center().h(px(104.));
                    for (i, m) in party_members.iter().take(3).enumerate() {
                        let ml = m.get("look").and_then(Value::as_str).unwrap_or("aurora");
                        let fkey = format!("party_big_{i}");
                        let sz = if i == 1 { 86.0 } else { 76.0 };
                        cluster = cluster.child(
                            div()
                                .when(i > 0, |d| d.ml(px(-20.)))
                                .rounded_full()
                                .border_2()
                                .border_color(p.paper)
                                .child(mote_face_animated(&fkey, ml, sz, false, big_mood)),
                        );
                    }
                    cluster.into_any_element()
                } else {
                    mote_face_animated("big", &look, 104.0, paused, big_mood)
                };
                inner = inner
                    .items_center()
                    .py(px(48.))
                    .child(face_el)
                    .child(
                        div()
                            .mt(px(14.))
                            .text_size(px(24.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .text_center()
                            .child(greeting),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .max_w(px(430.))
                            .text_size(px(13.5))
                            .line_height(px(21.))
                            .text_color(p.ink_muted)
                            .text_center()
                            .line_clamp(3)
                            .child(blurb),
                    );
                // Working indicator: a background job is running right now.
                if working && !paused && !work.is_empty() {
                    let w0 = &work[0];
                    let wt = w0.get("title").and_then(Value::as_str).unwrap_or("a job").to_string();
                    let ws = w0
                        .get("step")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("")
                        .to_string();
                    let we = w0.get("elapsed_secs").and_then(Value::as_u64).unwrap_or(0);
                    let label = if ws.is_empty() {
                        format!("Working on “{wt}”")
                    } else {
                        format!("Working on “{wt}” — {ws}")
                    };
                    let more = work.len().saturating_sub(1);
                    inner = inner.child(
                        div()
                            .mt(px(14.))
                            .max_w(px(520.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .px(px(13.))
                            .py(px(8.))
                            .rounded(px(16.))
                            .border_1()
                            .border_color(p.line_soft)
                            .bg(pill_bg)
                            .child(working_dot(rgb(0x0a84ff), "mote_empty_working_dot"))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .line_clamp(2)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .text_color(p.ink_faint)
                                    .child(if more > 0 {
                                        format!("+{more} more · {}", fmt_elapsed(we))
                                    } else {
                                        fmt_elapsed(we)
                                    }),
                            ),
                    );
                }
                if !jobs.is_empty() && !paused {
                    let mut pills = div()
                        .mt(px(18.))
                        .max_w(px(480.))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(6.));
                    for (i, j) in jobs.iter().take(4).enumerate() {
                        let jtitle = j.get("title").and_then(Value::as_str).unwrap_or("Standing job").to_string();
                        let jsched = j.get("schedule").and_then(Value::as_str).unwrap_or("").to_string();
                        let enabled = j.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                        let running = j.get("running").and_then(Value::as_bool).unwrap_or(false);
                        let dot = if running {
                            working_dot(rgb(0x0a84ff), "mote_pill_dot")
                        } else if enabled {
                            div().flex_none().size(px(6.)).rounded_full().bg(rgb(0x34c759)).into_any_element()
                        } else {
                            div().flex_none().size(px(6.)).rounded_full().bg(p.ink_faint).into_any_element()
                        };
                        pills = pills.child(
                            div()
                                .id(SharedString::from(format!("mote_empty_job_{i}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .px(px(11.))
                                .py(px(6.))
                                .rounded_full()
                                .border_1()
                                .border_color(p.line_soft)
                                .bg(pill_bg)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.paper_raised))
                                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                                    this.mote_profile_open = true;
                                    cx.notify();
                                }))
                                .child(dot)
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(if enabled { p.ink_muted } else { p.ink_faint })
                                        .child(format!("{jtitle} · {jsched}")),
                                ),
                        );
                    }
                    inner = inner.child(pills);
                }
            }
        } else {
            let last_user_pos = messages.iter().rposition(|m| m.1 == Role::User);
            for (i, (m_idx, role, text, reveal_ready, msg_streaming, ts)) in messages.iter().enumerate() {
                let prev_role = if i > 0 { Some(messages[i - 1].1) } else { None };
                let prev_ts = if i > 0 { Some(messages[i - 1].5) } else { None };
                // Day / long-gap separator, like a real text thread.
                if let Some(label) = chat_time_separator(*ts, prev_ts) {
                    inner = inner.child(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .pt(px(if i == 0 { 2.0 } else { 12.0 }))
                            .pb(px(10.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink_faint)
                                    .child(label),
                            ),
                    );
                }
                let next_role = messages.get(i + 1).map(|m| m.1);
                let cur_speaker = speaker_map.get(m_idx);
                let next_speaker = messages.get(i + 1).and_then(|m| speaker_map.get(&m.0));
                let prev_speaker = if i > 0 { speaker_map.get(&messages[i - 1].0) } else { None };
                let same_run = prev_role == Some(*role)
                    && (*role != Role::Assistant || prev_speaker == cur_speaker);
                let gap_top = if i == 0 {
                    0.0
                } else if same_run {
                    4.0
                } else {
                    14.0
                };
                match role {
                    Role::User => {
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        // If the very next message is a finished emoji-only
                        // reply, show it as a tapback reaction on this bubble
                        // instead of a separate full reply.
                        let reaction: Option<String> = messages.get(i + 1).and_then(|(_, r, t, _, st, _)| {
                            if *r == Role::Assistant && !*st && is_emoji_reaction(t) {
                                Some(t.trim().to_string())
                            } else {
                                None
                            }
                        });
                        let ends_run = next_role != Some(Role::User);
                        // @mentions become Discord-style highlight pills.
                        let bubble_content: AnyElement = if has_mention(trimmed, &mention_names) {
                            mention_pill_text(trimmed, &mention_names, true, &p)
                        } else {
                            div().whitespace_normal().child(trimmed.to_string()).into_any_element()
                        };
                        let mut wrap = div().relative().max_w(px(620.)).child(
                            div()
                                .max_w(px(620.))
                                .rounded(px(20.))
                                .when(ends_run, |d| d.rounded_br(px(6.)))
                                .bg(imsg_blue)
                                .px(px(16.))
                                .py(px(10.))
                                .text_size(px(15.))
                                .line_height(px(23.))
                                .text_color(rgb(0xffffff))
                                .whitespace_normal()
                                .child(bubble_content),
                        );
                        let has_reaction = reaction.is_some();
                        if let Some(emoji) = reaction {
                            // iMessage-style tapback: round badge overlapping the
                            // bubble's top-left corner.
                            wrap = wrap.child(
                                div()
                                    .absolute()
                                    .top(px(-13.))
                                    .left(px(-13.))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(p.line_soft)
                                    .bg(assistant_bg)
                                    .shadow_sm()
                                    .text_size(px(15.))
                                    .line_height(px(19.))
                                    .child(emoji),
                            );
                        }
                        let top_pad = if has_reaction { gap_top + 13.0 } else { gap_top };
                        let mut col = div().flex().flex_col().items_end().gap(px(2.)).child(wrap);
                        if last_user_pos == Some(i) {
                            col = col.child(
                                div()
                                    .pr(px(4.))
                                    .text_size(px(10.5))
                                    .text_color(p.ink_faint)
                                    .child("Delivered"),
                            );
                        }
                        inner = inner.child(
                            div().w_full().flex().justify_end().pt(px(top_pad)).child(col),
                        );
                    }
                    Role::Assistant => {
                        let trimmed = text.trim();
                        let is_last = i + 1 == messages.len();
                        // Already rendered as a reaction badge on the previous
                        // user bubble — don't also draw a reply bubble.
                        if *msg_streaming == false
                            && is_emoji_reaction(trimmed)
                            && prev_role == Some(Role::User)
                        {
                            continue;
                        }
                        // Party sender: this bubble belongs to a specific mote.
                        let sender_info: Option<(String, String)> = cur_speaker.map(|s| {
                            (
                                s.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string(),
                                s.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string(),
                            )
                        });
                        let ends_run =
                            next_role != Some(Role::Assistant) || next_speaker != cur_speaker;
                        // Wait a little before showing the typing dots so very
                        // fast replies never flash a "thinking" state. When
                        // sub-agents are already running, their board shows instead.
                        let subs = subs_map.get(m_idx);
                        let show_typing = trimmed.is_empty() && is_last && streaming_here && *reveal_ready && subs.is_none();
                        if trimmed.is_empty() && !show_typing && subs.is_none() {
                            continue;
                        }
                        if show_typing {
                            // Compact three-dot bubble (not a full-width card).
                            let mut dots = div().flex().flex_row().items_center().gap(px(5.)).h(px(22.));
                            for di in 0..3 {
                                let delay = di as f32 * 0.16;
                                dots = dots.child(
                                    div()
                                        .flex_none()
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(p.ink_muted)
                                        .with_animation(
                                            SharedString::from(format!("mote_typing_dot_{di}")),
                                            Animation::new(Duration::from_millis(1350))
                                                .repeat_synced()
                                                .with_easing(|t| t),
                                            move |d: Div, t| {
                                                // Raised-cosine pulse: eases in and out
                                                // with no hard bounce at the wrap.
                                                let phase = (t + delay) % 1.0;
                                                d.opacity(0.3 + 0.6 * smooth_pulse(phase))
                                            },
                                        ),
                                );
                            }
                            let typing_face_key = format!("mote_typing_face_{m_idx}");
                            let typing_look = sender_info.as_ref().map(|x| x.1.as_str()).unwrap_or(look.as_str());
                            let typing = div()
                                .flex()
                                .flex_none()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .h(px(40.))
                                .pl(px(7.))
                                .pr(px(15.))
                                .rounded(px(20.))
                                .border_1()
                                .border_color(p.line_soft)
                                .bg(assistant_bg)
                                .when(sender_info.is_none(), |d| {
                                    d.child(mote_face_animated(
                                        &typing_face_key,
                                        typing_look,
                                        24.0,
                                        paused,
                                        MoteMood::Thinking,
                                    ))
                                })
                                .child(dots);
                            inner = inner.child(assistant_bubble_row(
                                typing.into_any_element(),
                                sender_info,
                                gap_top,
                                &p,
                            ));
                        } else if trimmed.chars().count() <= 220 && subs.is_none() {
                            // Short plain replies hug their text (like an iMessage
                            // bubble) instead of stretching across the thread.
                            let bubble_content: AnyElement = if has_mention(trimmed, &mention_names) {
                                mention_pill_text(trimmed, &mention_names, false, &p)
                            } else {
                                div().whitespace_normal().child(trimmed.to_string()).into_any_element()
                            };
                            let bubble = div()
                                .max_w(px(620.))
                                .rounded(px(20.))
                                .when(ends_run, |d| d.rounded_bl(px(6.)))
                                .border_1()
                                .border_color(p.line_soft)
                                .bg(assistant_bg)
                                .px(px(16.))
                                .py(px(10.))
                                .text_size(px(15.))
                                .line_height(px(23.))
                                .text_color(p.ink)
                                .whitespace_normal()
                                .child(bubble_content);
                            inner = inner.child(assistant_bubble_row(
                                bubble.into_any_element(),
                                sender_info,
                                gap_top,
                                &p,
                            ));
                        } else {
                            // Long replies can carry artifacts — charts, tables,
                            // diagrams, documents, HTML/SVG previews. Render them
                            // through the same markdown + artifact path as the
                            // Chat view instead of a bare code block.
                            let prefix = format!("mote_md_{m_idx}");
                            let viewport_h = window.viewport_size().height.as_f32();
                            let layout = crate::ui::artifact::InlineArtifactLayout {
                                width: 664.0,
                                clip_top: 58.0,
                                clip_bottom: (viewport_h - 76.0).max(140.0),
                                allow_webview: false,
                            };
                            let mut card = div()
                                .w_full()
                                .rounded(px(18.))
                                .when(ends_run, |d| d.rounded_bl(px(6.)))
                                .border_1()
                                .border_color(p.line_soft)
                                .bg(assistant_bg)
                                .px(px(18.))
                                .py(px(14.));
                            if let Some(list) = subs {
                                card = card.child(self.render_subagents(
                                    chat_key.as_deref().unwrap_or(""),
                                    *m_idx,
                                    list,
                                    &p,
                                    window,
                                    cx,
                                ));
                            }
                            if !trimmed.is_empty() {
                                // Highlight @mentions inside the rendered markdown too.
                                let names_for_md = mention_names.clone();
                                card = card.child(crate::ui::markdown_view::with_mentions(
                                    names_for_md,
                                    || {
                                        crate::ui::artifact::render_message_body(
                                            self,
                                            chat_key.as_deref().unwrap_or(""),
                                            *m_idx,
                                            *msg_streaming,
                                            trimmed,
                                            layout,
                                            &p,
                                            &prefix,
                                            window,
                                            cx,
                                        )
                                    },
                                ));
                            }
                            inner = inner.child(assistant_bubble_row(
                                card.into_any_element(),
                                sender_info,
                                gap_top,
                                &p,
                            ));
                        }
                    }
                    Role::System => {}
                }
            }
        }

        let thread = div()
            .id("mote_thread_scroll")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.mote_thread_scroll)
            .px(px(22.))
            .pt(px(58.))
            .pb(px(12.))
            .child(div().w_full().flex().justify_center().child(inner));

        // --- Floating chat chrome: centered profile chip + top-right controls ---
        let chip_face: AnyElement = if is_party {
            let mut cluster = div().flex().flex_row().items_center();
            for (i, m) in party_members.iter().take(3).enumerate() {
                let ml = m.get("look").and_then(Value::as_str).unwrap_or("aurora");
                let key = format!("party_chip_{i}");
                cluster = cluster.child(
                    div()
                        .when(i > 0, |d| d.ml(px(-8.)))
                        .rounded_full()
                        .border_1()
                        .border_color(p.paper)
                        .child(mote_face_animated(
                            &key,
                            ml,
                            if i == 0 { 24.0 } else { 20.0 },
                            false,
                            page_mood,
                        )),
                );
            }
            cluster.into_any_element()
        } else {
            mote_face_animated("chip", &look, 24.0, paused, page_mood)
        };
        let chip = div()
            .id("mote_profile_chip")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .border_1()
            .border_color(p.line_soft)
            .bg(p.paper)
            .px(px(7.))
            .py(px(4.))
            .shadow_sm()
            .cursor_pointer()
            .occlude()
            .hover(move |s| s.bg(p.paper_raised))
            .active(move |s| s.opacity(0.85))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_menu_open = false;
                if this.party_selected.is_some() {
                    this.mote_party_edit(cx);
                } else {
                    this.mote_profile_open = true;
                    cx.notify();
                }
            }))
            .child(chip_face)
            .when(is_party, |d| {
                d.child(
                    div()
                        .rounded(px(5.))
                        .px(px(5.))
                        .py(px(1.))
                        .bg(p.overlay_hover)
                        .text_size(px(9.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink_muted)
                        .child(format!("PARTY · {}", party_members.len())),
                )
            })
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .whitespace_nowrap()
                    .child(name.clone()),
            )
            .when(streaming_here && !paused && !working, |d| {
                d.child(
                    div()
                        .flex_none()
                        .size(px(6.))
                        .rounded_full()
                        .bg(glow)
                        .with_animation(
                            "mote_chip_status",
                            Animation::new(Duration::from_millis(1600))
                                .repeat_synced()
                                .with_easing(|t| t),
                            |d: Div, t| d.opacity(0.35 + 0.65 * smooth_pulse(t)),
                        ),
                )
            })
            .when(working && !paused, |d| {
                // Background work in progress: pulsing dot + "Working".
                d.child(working_dot(glow, "mote_chip_working_dot")).child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink_muted)
                        .whitespace_nowrap()
                        .child("Working"),
                )
            })
            .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 13.));
        let top_chip = div()
            .absolute()
            .top(px(10.))
            .left(px(0.))
            .right(px(0.))
            .flex()
            .justify_center()
            .child(chip);

        let top_controls = div()
            .absolute()
            .top(px(10.))
            .right(px(14.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .child(ghost_icon_btn(
                "mote_menu_btn",
                IconName::Ellipsis,
                menu_open,
                &p,
                cx,
                |this, _window, cx| {
                    this.mote_menu_open = !this.mote_menu_open;
                    cx.notify();
                },
            ))
            .when(!is_party, |d| {
                d.child(ghost_icon_btn(
                    "mote_pause_btn",
                    if paused { IconName::Play } else { IconName::Pause },
                    false,
                    &p,
                    cx,
                    |this, _window, cx| this.mote_toggle_pause(cx),
                ))
            })
            .child(ghost_icon_btn(
                "mote_edit_btn",
                IconName::SlidersHorizontal,
                profile_open || party_editor_open,
                &p,
                cx,
                |this, _window, cx| {
                    this.mote_menu_open = false;
                    if this.party_selected.is_some() {
                        this.mote_party_edit(cx);
                    } else {
                        this.mote_profile_open = true;
                        cx.notify();
                    }
                },
            ));

        // --- Messages waiting on the live reply (steered mid-run) ---
        let queued_row: Option<AnyElement> = if queued_items.is_empty() {
            None
        } else {
            let mut chips = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .max_w(px(700.));
            for (i, item) in queued_items.iter().enumerate() {
                let kind = item.get("kind").and_then(Value::as_str).unwrap_or("steer");
                let kind_label = match kind {
                    "steer" => "Sending next",
                    "follow_up" => "Queued",
                    _ => "Queued",
                };
                let text = item
                    .get("text")
                    .and_then(Value::as_str)
                    .or_else(|| item.get("message").and_then(Value::as_str))
                    .unwrap_or("")
                    .to_string();
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("mote_queue_chip_{i}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .max_w(px(320.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.line_soft)
                        .bg(pill_bg)
                        .py(px(4.))
                        .px(px(11.))
                        .text_size(px(11.5))
                        .text_color(p.ink_muted)
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink_soft)
                                .child(kind_label),
                        )
                        .child(div().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child(text)),
                );
            }
            Some(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .justify_center()
                    .px(px(20.))
                    .pt(px(6.))
                    .child(chips)
                    .into_any_element(),
            )
        };

        // --- Composer: one rounded pill with +, input, mic and blue send ---
        let can_send = has_text && !paused;
        let plus_btn = div()
            .id("mote_menu_plus")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded_full()
            .cursor_pointer()
            .when(menu_open, |d| d.bg(p.overlay_hover))
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.75))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_menu_open = !this.mote_menu_open;
                cx.notify();
            }))
            .child(widgets::icon(IconName::Plus, p.ink_soft, 18.));
        // Dictation, as in the main box: tap to talk, tap again to write it down.
        let (listening, writing) = if self.voice_into_mote { (self.voice_listening, self.voice_writing) } else { (false, false) };
        let mic_tip: &'static str = if listening { "Stop and write it down" } else if writing { "Writing it down…" } else { "Talk instead of typing" };
        let mic_btn = div()
            .id("mote_voice")
            .role(gpui::Role::Button)
            .aria_label(mic_tip)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded_full()
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(mic_tip).build(window, cx))
            .when(writing, |d| d.opacity(0.5))
            .when(!writing, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .active(move |s| s.opacity(0.75))
                    .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                        this.mote_toggle_voice(window, cx);
                        cx.notify();
                    }))
            })
            .child(if listening {
                widgets::icon(IconName::Square, imsg_blue.into(), 14.)
            } else {
                widgets::icon(IconName::Mic, p.ink_muted, 17.)
            });
        let send_btn = div()
            .id("mote_send")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(34.))
            .rounded_full()
            .bg(imsg_blue)
            .opacity(if can_send { 1.0 } else { 0.55 })
            .cursor_pointer()
            .when(can_send, |d| {
                d.hover(move |s| s.opacity(0.88)).active(move |s| s.opacity(0.78))
            })
            .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                this.mote_send_message(window, cx);
            }))
            .child(widgets::icon(IconName::ArrowUp, rgb(0xffffff), 17.));
        // Discord-style @mention picker: typing @ in a party chat shows the
        // closest matching members above the composer (↑/↓, Enter/Tab, click).
        let mention_state = if is_party && !paused {
            self.mote_mention_state(cx)
        } else {
            None
        };
        let mut composer_box = div().relative().w_full().max_w(px(700.)).flex().flex_col();
        if let Some((_, matches)) = &mention_state {
            let sel = self.mote_mention_index.min(matches.len().saturating_sub(1));
            let (pop_bg, pop_border) = if p.is_dark {
                (rgb(0x242428), rgb(0x3a3a40))
            } else {
                (rgb(0xffffff), p.line)
            };
            let mut popup = div()
                .id("mote_mention_popup")
                .absolute()
                .bottom(px(58.))
                .left(px(6.))
                .w(px(300.))
                .flex()
                .flex_col()
                .p(px(6.))
                .rounded(px(14.))
                .border_1()
                .border_color(pop_border)
                .bg(pop_bg)
                .shadow_lg()
                .occlude()
                .with_animation(
                    "mote_mention_in",
                    Animation::new(Duration::from_millis(120))
                        .with_easing(crate::ui::views::ease_smooth),
                    |d: Stateful<Div>, t| d.opacity(t),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .px(px(8.))
                        .pt(px(4.))
                        .pb(px(3.))
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink_faint)
                                .child("MEMBERS"),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(p.ink_faint)
                                .child("↑↓ · Enter"),
                        ),
                );
            for (i, m) in matches.iter().take(6).enumerate() {
                let mname = m.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
                let ml = m.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
                let mpaused = m.get("paused").and_then(Value::as_bool).unwrap_or(false);
                let pick = mname.clone();
                popup = popup.child(
                    div()
                        .id(SharedString::from(format!("mote_mention_opt_{i}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.))
                        .w_full()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .when(i == sel, |d| d.bg(p.overlay_selected))
                        .cursor_pointer()
                        .occlude()
                        .hover(move |s| s.bg(p.overlay_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                                this.mote_mention_choose(&pick, window, cx);
                            }),
                        )
                        .child(mote_face_glyph(&ml, 22.0, mpaused))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.ink)
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(format!("@{mname}")),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(p.ink_faint)
                                        .child(if mpaused { "Paused" } else { "Mote" }),
                                ),
                        )
                        .when(i == sel, |d| {
                            d.child(widgets::icon(IconName::CornerDownLeft, p.ink_faint, 12.))
                        }),
                );
            }
            composer_box = composer_box.child(popup);
        }
        composer_box = composer_box.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .h(px(50.))
                .rounded(px(25.))
                .border_1()
                .border_color(pill_border)
                .bg(pill_bg)
                .pl(px(8.))
                .pr(px(8.))
                .when(paused, |d| d.opacity(0.78))
                .child(plus_btn)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                            if this.mote_mention_key(ev, window, cx) {
                                cx.stop_propagation();
                            }
                        }))
                        .child(
                            Input::new(&self.mote_message_input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .cleanable(false)
                                .text_size(px(15.))
                                .h(px(36.)),
                        ),
                )
                .child(mic_btn)
                .child(send_btn),
        );
        let composer = div()
            .flex_none()
            .w_full()
            .flex()
            .justify_center()
            .px(px(20.))
            .pt(px(4.))
            .pb(px(16.))
            .child(composer_box);

        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .text_color(p.ink)
            .child(thread)
            .when_some(queued_row, |d, row| d.child(row))
            .child(composer)
            .child(top_chip)
            .child(top_controls);
        if profile_open && !is_party {
            root = root.child(self.mote_profile_overlay(&p, cx));
        }
        if party_editor_open {
            root = root.child(self.mote_party_overlay(&p, cx));
        }
        root.into_any_element()
    }
}
