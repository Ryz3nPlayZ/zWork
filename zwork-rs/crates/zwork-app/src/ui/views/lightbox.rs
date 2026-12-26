//! A picture shown full size over the app (React's `Lightbox.tsx`). Escape, the close button or a
//! click outside the picture closes it.

use super::*;
use crate::ui::motion;
use std::path::PathBuf;

/// What the lightbox shows.
#[derive(Clone)]
pub(crate) struct Lightbox {
    pub path: PathBuf,
    pub alt: String,
    /// A line under the picture: its name, or what it was made from.
    pub caption: Option<String>,
    /// The picture's own size, to fit it to the window.
    size: Option<(u32, u32)>,
    focus: FocusHandle,
    /// Where the keyboard was, to give it back on close.
    before: Option<FocusHandle>,
}

/// The picture's size on screen: its own, shrunk to fit `room` (never enlarged, as React's
/// `max-w-full max-h-[calc(100vh-120px)] object-contain`).
fn fit((w, h): (u32, u32), room: (f32, f32)) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let s = (room.0 / w).min(room.1 / h).min(1.);
    (w * s, h * s)
}

impl Root {
    pub(crate) fn open_lightbox(&mut self, path: PathBuf, alt: String, caption: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let size = image::image_dimensions(&path).ok();
        let focus = cx.focus_handle();
        let before = window.focused(cx);
        window.focus(&focus, cx);
        self.lightbox = Some(Lightbox { path, alt, caption, size, focus, before });
        cx.notify();
    }

    pub(crate) fn close_lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lb) = self.lightbox.take() {
            window.focus(&lb.before.unwrap_or_else(|| self.focus_handle.clone()), cx);
            cx.notify();
        }
    }

    pub(crate) fn render_lightbox(&self, lb: &Lightbox, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let view = window.viewport_size();
        let room = ((view.width.as_f32() - 48.).max(48.), (view.height.as_f32() - 120.).max(48.));
        let close = page::clickable("lightbox_close", "Close", &p, cx, |this, window, cx| this.close_lightbox(window, cx))
            .absolute()
            .top(px(16.))
            .right(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded(px(8.))
            .hover(|s| s.bg(white().opacity(0.10)))
            .child(widgets::icon(IconName::X, rgba(0xffffffcc), 16.));
        let picture = img(lb.path.clone()).object_fit(ObjectFit::Contain).rounded(px(8.));
        let picture = match lb.size {
            Some(size) => {
                let (w, h) = fit(size, room);
                picture.w(px(w)).h(px(h))
            }
            None => picture.max_w(px(room.0)).max_h(px(room.1)),
        };
        let keep = |d: Div| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        div()
            .id("lightbox")
            .track_focus(&lb.focus)
            .role(Role::Dialog)
            .aria_label(SharedString::from(lb.alt.clone()))
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .p(px(24.))
            .bg(black().opacity(0.75))
            .occlude()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_lightbox(window, cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.close_lightbox(window, cx)))
            .child(close)
            // A click on the picture or its caption keeps it open.
            .child(keep(div().rounded(px(8.)).shadow_lg().child(picture)))
            .children(lb.caption.clone().map(|c| keep(div().max_w(px(640.)).line_clamp(2).text_size(px(12.5)).text_color(white().opacity(0.75)).child(c))))
            .with_animation("lightbox_in", Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |d, t| d.opacity(t))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::fit;
    use core::prelude::v1::test;

    #[test]
    fn a_picture_shrinks_to_the_window_and_never_grows() {
        assert_eq!(fit((3000, 1000), (1000., 640.)), (1000., 1000. / 3.));
        assert_eq!(fit((1000, 3000), (1000., 600.)), (200., 600.));
        assert_eq!(fit((40, 30), (1000., 600.)), (40., 30.));
    }
}
