//! Ctrl/Cmd+K quick search: type, arrow keys, Enter to jump. Esc or a click
//! outside closes it. The list itself comes from `crate::palette`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Root, View};
use crate::palette::{self, Action, Entry, Target};
use crate::ui::widgets;

impl Root {
    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen != crate::app::Screen::Main {
            return;
        }
        self.palette_open = true;
        self.palette_index = 0;
        self.palette_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette_open {
            return;
        }
        self.palette_open = false;
        if self.view == View::Chat {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn palette_results(&self, cx: &App) -> Vec<Entry> {
        palette::results(&self.chat_summaries, self.palette_input.read(cx).value().as_ref())
    }

    fn palette_pick(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = false;
        match entry.target {
            Target::Chat(id) => self.open_chat(&id, window, cx),
            Target::Action(Action::NewChat) => {
                self.new_chat(cx);
                self.focus_composer(window, cx);
            }
            Target::Action(a) => {
                let view = match a {
                    Action::Settings => View::Settings,
                    Action::Today => View::Today,
                    Action::Inbox => View::Inbox,
                    Action::Notes => View::Notes,
                    Action::Scheduled => View::Scheduled,
                    _ => View::Projects,
                };
                self.open_view(view, window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn on_palette_event(
        this: &mut Root,
        _entity: &Entity<gpui_kit::component::input::InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        if !this.palette_open {
            return;
        }
        match event {
            InputEvent::PressEnter { .. } => {
                let r = this.palette_results(cx);
                if let Some(e) = r.get(this.palette_index.min(r.len().saturating_sub(1))).cloned() {
                    this.palette_pick(e, window, cx);
                }
            }
            InputEvent::Change => {
                this.palette_index = 0;
                cx.notify();
            }
            _ => {}
        }
    }

    /// Up / Down / Esc, caught before the text field sees them.
    fn palette_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let n = self.palette_results(cx).len();
        match key {
            "down" | "up" => {
                self.palette_index = if key == "down" {
                    (self.palette_index + 1).min(n.saturating_sub(1))
                } else {
                    self.palette_index.saturating_sub(1)
                };
                self.palette_scroll.scroll_to_item(self.palette_index);
                cx.notify();
            }
            "escape" => self.close_palette(window, cx),
            _ => return false,
        }
        true
    }

    pub(crate) fn render_palette(&self, pane_left: f32, seam: f32, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let results = self.palette_results(cx);
        let active = self.palette_index.min(results.len().saturating_sub(1));

        let mut list = div()
            .id("palette_list")
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(360.))
            .overflow_y_scroll()
            .track_scroll(&self.palette_scroll)
            .py(px(4.));
        for (i, e) in results.iter().enumerate() {
            let is_chat = matches!(e.target, Target::Chat(_));
            let entry = e.clone();
            let label = if e.label.trim().is_empty() { "Untitled chat".to_string() } else { e.label.clone() };
            list = list.child(
                div()
                    .id(SharedString::from(format!("palette_row_{i}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .mx(px(6.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(10.)) // 16px card minus the 6px inset
                    .cursor_pointer()
                    .when(i == active, |d| d.bg(p.overlay_hover))
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, w, cx| this.palette_pick(entry.clone(), w, cx)))
                    .child(widgets::icon(if is_chat { IconName::MessageCircle } else { IconName::CornerDownLeft }, p.ink_muted, 14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(13.)).text_color(p.ink).whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
                            .when(!e.detail.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(p.ink_muted)
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(e.detail.clone()),
                                )
                            }),
                    ),
            );
        }
        if results.is_empty() {
            list = list.child(div().px(px(16.)).py(px(14.)).text_size(px(12.5)).text_color(p.ink_muted).child("Nothing matches."));
        }

        let card = div()
            .w_full()
            .max_w(px(520.))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow_xl()
            .overflow_hidden()
            .occlude()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.palette_key(ev.keystroke.key.as_ref(), window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .h(px(46.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(widgets::icon(IconName::Search, p.ink_muted, 15.))
                    .child(
                        div().flex_1().child(
                            Input::new(&self.palette_input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .cleanable(false),
                        ),
                    ),
            )
            .child(list);

        div()
            .id("palette_overlay")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            // Dimmed behind, as the dialogs and the web app's search are.
            .bg(black().opacity(super::page::SCRIM))
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _ev: &MouseDownEvent, w, cx| this.close_palette(w, cx)))
            .child(
                div()
                    .absolute()
                    .top(px(seam))
                    .left(px(pane_left))
                    .right(px(seam))
                    .bottom(px(seam))
                    .flex()
                    .justify_center()
                    // Top-aligned: as tall as its results, not stretched down the window.
                    .items_start()
                    .px(px(16.))
                    .pt(px(90.))
                    .child(card.with_animation(
                        "palette_in",
                        Animation::new(super::motion::DUR_FADE).with_easing(super::motion::ease_smooth),
                        |el, t| el.opacity(t),
                    )),
            )
            .into_any_element()
    }
}
