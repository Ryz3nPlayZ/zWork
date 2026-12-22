//! Boot / early loading screen: a quiet, minimal local-engine splash.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Root;
use crate::theme::Palette;
use crate::ui::widgets::{self, BtnKind};

fn logo_path(p: &Palette) -> &'static str {
    if p.is_dark {
        "brand/zwork-paper.svg"
    } else {
        "brand/zwork-ink.svg"
    }
}

pub(crate) fn render(root: &Root, _window: &mut Window, cx: &mut Context<Root>) -> AnyElement {
    let p = root.palette;

    let build_bar = move |t: f32| {
        div()
            .h_full()
            .w(px(64.))
            .ml(px(t * 116.))
            .rounded_full()
            .bg(p.ink.opacity(0.55))
    };
    let bar = div()
        .flex()
        .flex_row()
        .items_center()
        .w(px(180.))
        .h(px(3.))
        .rounded_full()
        .bg(p.ink.opacity(0.08))
        .overflow_hidden()
        .child(build_bar(0.0).with_animation(
            "boot_progress",
            Animation::new(Duration::from_millis(1500))
                .repeat()
                .with_easing(move |t| 0.5 - 0.5 * (t * TAU).cos()),
            move |_el, d| build_bar(d),
        ));

    let mut center = div()
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .w_full()
        .h_full()
        .gap(px(12.))
        .child(
            svg()
                .path(logo_path(&p))
                .flex_none()
                .size(px(64.))
                .text_color(p.ink),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child("zWork"),
        );

    if let Some(err) = root.boot_error.clone() {
        center = center.child(
            div()
                .mt(px(14.))
                .w(px(420.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(16.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.error.opacity(0.30))
                .bg(p.paper_raised)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(10.))
                        .child(widgets::icon(IconName::TriangleAlert, p.error, 16.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.ink)
                                        .child("Couldn't start the local engine"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .line_height(px(19.))
                                        .text_color(p.ink_muted)
                                        .child(err),
                                ),
                        ),
                )
                .child(
                    div().flex().flex_row().justify_end().child(widgets::button(
                        "boot_retry",
                        "Try again",
                        BtnKind::Primary,
                        &p,
                        false,
                        cx,
                        |this, _w, cx| {
                            this.boot_error = None;
                            this.reconnect();
                            this.spawn_boot();
                            cx.notify();
                        },
                    )),
                ),
        );
    } else {
        center = center
            .child(div().mt(px(20.)).child(bar))
            .child(
                div()
                    .mt(px(4.))
                    .text_size(px(12.5))
                    .text_color(p.ink_muted)
                    .child("Starting the local engine…"),
            );
    }

    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(p.paper_sunken)
        .font_family("Inter")
        // Whole background drags the window; only the Retry button occludes it.
        .child(root.chrome_drag_surface("boot_bg_drag", cx))
        .child(center)
        .into_any_element()
}
