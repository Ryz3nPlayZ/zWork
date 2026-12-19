//! Composer listening state: a prismatic voice aura around the card.
//!
//! The pixels come from the `zwork-voice` fragment shader (signed-distance
//! rounded frame + flowing palette + falloff profiles). This module only
//! feeds it GPUI: a looping `with_animation` supplies the phase, the canvas
//! paint callback evaluates the shader at the card's measured size and uploads
//! the result as a straight-alpha texture through `Window::paint_image`.
//! A fresh `RenderImage` is minted per frame; GPUI drops the previous frame's
//! atlas tile once its `Arc` goes away, so nothing accumulates while listening.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::ui::chat::ease_out_soft;

/// Padding around the composer card for the stroke's sub-pixel shoulder, in
/// logical px. The layer is inset by this much on every side, and the card rect
/// inside the shader is offset by it.
pub const PAD: f32 = 8.0;
/// Composer card corner radius, mirrored into the shader's SDF.
pub const RADIUS: f32 = 16.0;

const LOOP_MS: u64 = (zwork_voice::LOOP_SECONDS * 1000.0) as u64;

/// Absolutely positioned aura layer for a `relative()` composer card.
///
/// Mount it while listening; `fading_out` plays the exit fade once listening
/// stops (the caller keeps the layer mounted until the fade ends).
pub fn layer(dark: bool, fading_out: bool) -> AnyElement {
    let palette = if dark { zwork_voice::DARK } else { zwork_voice::LIGHT };
    let frame_at = move |t: f32| -> Canvas<()> {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| paint_aura(bounds, window, palette, t),
        )
        .size_full()
    };

    let animated = frame_at(0.0).with_animation(
        "composer_voice_aura",
        Animation::new(Duration::from_millis(LOOP_MS))
            .repeat_synced()
            .with_easing(|d| d)
            .with_max_fps(60.0),
        move |_old: Canvas<()>, t| frame_at(t),
    );

    let layer = div()
        .absolute()
        .top(px(-PAD))
        .left(px(-PAD))
        .right(px(-PAD))
        .bottom(px(-PAD))
        .child(animated);

    if fading_out {
        layer
            .with_animation(
                "composer_voice_aura_out",
                Animation::new(Duration::from_millis(280)).with_easing(ease_out_soft()),
                |d: Div, t| d.opacity(1.0 - t),
            )
            .into_any_element()
    } else {
        layer
            .with_animation(
                "composer_voice_aura_in",
                Animation::new(Duration::from_millis(380)).with_easing(ease_out_soft()),
                |d: Div, t| d.opacity(t),
            )
            .into_any_element()
    }
}

fn paint_aura(bounds: Bounds<Pixels>, window: &mut Window, palette: zwork_voice::VoicePalette, phase: f32) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w < 2.0 * PAD + 8.0 || h < 2.0 * PAD + 8.0 {
        return;
    }
    // One texel per logical pixel. GPUI's image sprite samples linearly, so
    // fractional-DPI displays just get a smooth upscale.
    let iw = w.round().max(1.0) as u32;
    let ih = h.round().max(1.0) as u32;
    let sx = iw as f32 / w;
    let sy = ih as f32 / h;

    let frame = zwork_voice::AuraFrame {
        width: iw,
        height: ih,
        card_x: PAD * sx,
        card_y: PAD * sy,
        card_w: (w - 2.0 * PAD) * sx,
        card_h: (h - 2.0 * PAD) * sy,
        radius: RADIUS * sx.min(sy),
        phase,
        palette,
    };

    let mut bytes = Vec::new();
    zwork_voice::render(&frame, &mut bytes);
    let Some(buffer) = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(iw, ih, bytes) else {
        return;
    };
    // `zwork-voice` writes BGRA (the byte order GPUI's image atlas expects);
    // `Rgba` here is only a byte container, no channel conversion happens.
    let data = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    let _ = window.paint_image(bounds, bounds, Corners::default(), data, 0, false);
}
