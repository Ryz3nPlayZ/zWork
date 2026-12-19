//! Brand-logo thinking spinner for the assistant avatar.
//!
//! The zWork mark is a six-blade pinwheel, so a full turn is six identical
//! 60° steps. The spinner leans into that: every beat ([`BEAT_MS`]) the mark
//! eases forward exactly one blade with the house `ease-snap` curve while
//! swelling ~13% mid-beat, then settles square on the next blade. Because 60°
//! maps the mark onto itself, the motion reads as a crisp mechanical ratchet
//! rather than a plain spin, and the six-beat loop closes seamlessly in both
//! time and shape. No chip, no circle — just the mark itself in the avatar slot.
//!
//! The mark is the assistant's avatar for the whole reply:
//!   * [`entering`] — thinking: fades/rises in and starts ticking,
//!   * [`live`] — answer streaming: keeps ticking (same synced clock),
//!   * [`exit`] — reply finished: fades/lifts out,
//!   * [`resting`] — the same mark still, under the exit fade, and forever after.
//! Reduced motion gets the static start frame.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::Palette;
use crate::ui::chat::{ease_out_soft, ease_snap};

/// Avatar slot diameter (logical px).
pub const SLOT: f32 = 28.0;
/// Brand mark size inside the slot.
const MARK: f32 = 20.0;
/// One beat: one blade (60°) with `ease-snap`.
const BEAT_MS: u64 = 470;
/// Six blades = one full turn; the loop is seamless in time and shape.
const LOOP_MS: u64 = BEAT_MS * 6;

fn mark_path(p: &Palette) -> &'static str {
    if p.is_dark {
        "brand/zwork-paper.svg"
    } else {
        "brand/zwork-ink.svg"
    }
}

fn slot_box() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(SLOT))
}

/// One spinner frame: the bare mark rotated `angle` and scaled `scale`.
fn frame(p: &Palette, angle: f32, scale: f32) -> Div {
    slot_box().child(
        svg()
            .path(mark_path(p))
            .flex_none()
            .size(px(MARK))
            .text_color(p.ink)
            .with_transformation(
                Transformation::rotate(radians(angle)).with_scaling(size(scale, scale)),
            ),
    )
}

/// Loop frame at phase `t` in `0..1`: six eased 60° beats per turn.
fn beat_frame(p: &Palette, t: f32) -> Div {
    let beats = t * 6.0;
    let whole = beats.floor();
    let u = (beats - whole).clamp(0.0, 1.0);
    let eased = ease_snap()(u);
    let angle = -(whole + eased) * (std::f32::consts::TAU / 6.0);
    let swell = (std::f32::consts::PI * eased).sin();
    let scale = 1.0 + 0.13 * swell;
    frame(p, angle, scale)
}

fn spinner(p: &Palette, anim_id: &'static str) -> AnimationElement<Div> {
    let p = *p;
    let frame_at = move |t: f32| -> Div { beat_frame(&p, t) };
    frame_at(0.0).with_animation(
        anim_id,
        Animation::new(Duration::from_millis(LOOP_MS))
            .repeat_synced()
            .with_easing(|d| d)
            .with_max_fps(60.0),
        move |_old: Div, t| frame_at(t),
    )
}

/// Thinking: the logo spinner fades and rises into the avatar slot and starts
/// ticking.
pub fn entering(p: &Palette) -> AnyElement {
    div()
        .mt(px(2.))
        .flex()
        .flex_none()
        .child(spinner(p, "thinking_logo_spin"))
        .with_animation(
            "thinking_logo_in",
            Animation::new(Duration::from_millis(380)).with_easing(ease_out_soft()),
            |d: Div, t| d.opacity(t).relative().top(px(3.0 * (1.0 - t))),
        )
        .into_any_element()
}

/// Answer streaming: the logo keeps ticking (same shared-clock loop as
/// [`entering`], so the hand-off is invisible).
pub fn live(p: &Palette) -> AnyElement {
    div()
        .mt(px(2.))
        .flex()
        .flex_none()
        .child(spinner(p, "thinking_logo_spin"))
        .into_any_element()
}

/// Reply finished: the spinner fades and lifts out while [`resting`] fades in
/// underneath. No top margin — the caller stacks it over the resting avatar.
pub fn exit(p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .child(spinner(p, "thinking_logo_spin_out"))
        .with_animation(
            "thinking_logo_out",
            Animation::new(Duration::from_millis(320)).with_easing(ease_out_soft()),
            |d: Div, t| d.opacity(1.0 - t).relative().top(px(-2.5 * t)),
        )
        .into_any_element()
}

/// Resting assistant avatar: the same brand mark, still, in its slot.
pub fn resting(p: &Palette) -> Div {
    slot_box().mt(px(2.)).child(
        svg()
            .path(mark_path(p))
            .flex_none()
            .size(px(MARK))
            .text_color(p.ink),
    )
}
