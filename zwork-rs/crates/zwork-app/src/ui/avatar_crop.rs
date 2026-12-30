//! Full-screen profile picture crop editor (ChatGPT/Codex style): a dark
//! window-filling overlay with a large circular preview you drag to reposition
//! and zoom with the wheel or the slider below, then Save to crop a 256px
//! square avatar or Cancel to leave the current picture untouched.

use gpui_kit::assets::IconName;
use gpui_kit::base::slider::{SliderIndicator, SliderThumb, SliderTrack};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::path::PathBuf;

use crate::app::{Root, AVATAR_STAGE};
use crate::ui::widgets;

impl Root {
    pub(crate) fn render_avatar_crop_overlay(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(crop) = self.avatar_crop.as_ref() else {
            return div().into_any_element();
        };
        let zoom_pct = ((crop.zoom - 1.0) / 2.0).clamp(0.0, 1.0);
        let zoom_label = format!("{:.1}×", crop.zoom);

        // Circular crop stage: drag to pan, wheel to zoom. GPUI only clips
        // rectangles, so the circle is baked into the preview PNG's alpha.
        let preview: AnyElement = match crop.preview_path.as_ref() {
            Some(path) => img(PathBuf::from(path))
                .size(px(AVATAR_STAGE))
                .rounded_full()
                .object_fit(ObjectFit::Fill)
                .into_any_element(),
            None => div()
                .size(px(AVATAR_STAGE))
                .rounded_full()
                .bg(rgba(0x1a1a20))
                .into_any_element(),
        };
        let stage = div()
            .id("avatar_crop_stage")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(AVATAR_STAGE))
            .rounded_full()
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _w, cx| {
                    this.avatar_crop_drag_start(ev.position.x.into(), ev.position.y.into(), cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    this.avatar_crop_drag_move(ev.position.x.into(), ev.position.y.into(), cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _w, cx| this.avatar_crop_drag_end(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _w, cx| this.avatar_crop_drag_end(cx)),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                let lines = match ev.delta {
                    ScrollDelta::Pixels(pt) => f32::from(pt.y) / 24.0,
                    ScrollDelta::Lines(pt) => pt.y,
                };
                let Some(crop) = this.avatar_crop.as_ref() else { return };
                let next = (crop.zoom + lines * 0.08).clamp(1.0, 3.0);
                this.avatar_zoom_slider
                    .update(cx, |state, cx| state.set_value(next, window, cx));
                this.set_avatar_crop_zoom(next, cx);
            }))
            .child(preview);

        let stage_wrap = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_full()
            .p(px(4.))
            .bg(rgba(0xffffff).opacity(0.12))
            .child(stage);

        // Zoom slider: thin track with a white fill and a compact white thumb.
        let zoom_slider = div()
            .relative()
            .w(px(260.))
            .h(px(28.))
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .left(px(8.))
                    .right(px(8.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgba(0xffffff).opacity(0.22))
                    .child(
                        div()
                            .h_full()
                            .w(relative(zoom_pct))
                            .rounded_full()
                            .bg(rgba(0xffffffff)),
                    ),
            )
            .child(
                SliderTrack::new(&self.avatar_zoom_slider)
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .w_full()
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        SliderIndicator::new(&self.avatar_zoom_slider)
                            .relative()
                            .w_full()
                            .h(px(28.))
                            .child(
                                SliderThumb::new(&self.avatar_zoom_slider)
                                    .axis(Axis::Horizontal)
                                    .absolute()
                                    .top(px(6.))
                                    .left(relative(zoom_pct))
                                    .ml(px(-8.))
                                    .size(px(16.))
                                    .rounded_full()
                                    .bg(rgba(0xffffffff))
                                    .cursor_grabbing(),
                            ),
                    ),
            );

        let zoom_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xffffff).opacity(0.62))
                    .child("Zoom"),
            )
            .child(zoom_slider)
            .child(
                div()
                    .w(px(40.))
                    .text_size(px(12.))
                    .text_color(rgba(0xffffff).opacity(0.78))
                    .child(zoom_label),
            );

        let cancel_btn = div()
            .id("avatar_crop_cancel")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(36.))
            .px(px(16.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgba(0xffffff).opacity(0.20))
            .bg(rgba(0xffffff).opacity(0.04))
            .cursor_pointer()
            .hover(move |s| s.bg(rgba(0xffffff).opacity(0.10)))
            .active(move |s| s.opacity(0.85))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.cancel_avatar_crop(cx)))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xffffff).opacity(0.86))
                    .child("Cancel"),
            );

        let save_btn = div()
            .id("avatar_crop_save")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(36.))
            .px(px(18.))
            .rounded(px(10.))
            .bg(rgba(0xf7f7f8ff))
            .cursor_pointer()
            .hover(move |s| s.opacity(0.9))
            .active(move |s| s.opacity(0.82))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.save_avatar_crop(cx)))
            .child(widgets::icon(IconName::Check, rgba(0x16161aff), 14.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(0x16161aff))
                    .child("Save picture"),
            );

        // Full-window dark overlay, above every other layer.
        div()
            .id("avatar_crop_overlay")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .occlude()
            .bg(rgba(0x0b0b0fff).opacity(0.90))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .p(px(24.))
            .on_mouse_down(MouseButton::Left, |_ev, _w, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(18.))
                            .line_height(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgba(0xffffffff))
                            .child("Edit profile picture"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgba(0xffffff).opacity(0.58))
                            .child("Drag to reposition · scroll or use the slider to zoom"),
                    ),
            )
            .child(stage_wrap)
            .child(zoom_row)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .pt(px(2.))
                    .child(cancel_btn)
                    .child(save_btn),
            )
            .into_any_element()
    }
}
