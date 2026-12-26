//! Ctrl/Cmd+K quick search: type, arrow keys, Enter to jump. Esc or a click
//! outside closes it. The list itself comes from `crate::palette`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Root, SettingsTab, View};
use crate::palette::{self, Action, Entry, Target};
use crate::ui::views::alpha;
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
            Target::Action(Action::Projects) => self.open_view(View::Projects, window, cx),
            Target::Action(a) => {
                let tab = match a {
                    Action::Models => SettingsTab::Models,
                    Action::Memory => SettingsTab::Memory,
                    Action::Usage | Action::Plan => SettingsTab::Usage,
                    Action::Connectors => SettingsTab::Connectors,
                    Action::Skills => SettingsTab::Skills,
                    _ => SettingsTab::General,
                };
                self.open_view(View::Settings, window, cx);
                self.open_settings_tab(tab, cx);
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

    /// React's SearchModal: a command field with an ESC key, Actions and Recent chats with the
    /// match highlighted, the row under the pointer or arrows marked, and a key hint footer.
    pub(crate) fn render_palette(&self, pane_left: f32, seam: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let results = self.palette_results(cx);
        let query = self.palette_input.read(cx).value().to_string();
        let active = self.palette_index.min(results.len().saturating_sub(1));
        let now = chrono::Local::now();
        let vh = window.viewport_size().height.as_f32();
        let kbd = |text: String, size: f32| {
            div().flex_none().px(px(5.)).rounded(px(4.)).font_family("Consolas").border_1().border_color(p.line).bg(p.paper).text_size(px(size)).line_height(px(16.)).text_color(p.ink_faint).child(text)
        };
        let heading = |text: &'static str| div().px(px(16.)).pb(px(4.)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink_faint).child(text.to_uppercase());
        // The matched part in the accent, on a light accent wash.
        let marked = |text: &str, size: f32, color: Rgba| -> AnyElement {
            let line = div().flex().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_size(px(size)).text_color(color);
            match crate::palette::find_match(text, &query) {
                // The words before the match give way first, so a late match stays in sight.
                Some((a, b)) => line
                    .child(div().flex_shrink(1.).min_w(px(0.)).truncate().child(text[..a].to_string()))
                    .child(div().flex_none().rounded(px(2.)).bg(alpha(p.accent, 0.2)).text_color(p.accent).child(text[a..b].to_string()))
                    .child(div().min_w(px(0.)).truncate().child(text[b..].to_string()))
                    .into_any_element(),
                None => line.child(div().min_w(px(0.)).truncate().child(text.to_string())).into_any_element(),
            }
        };
        let first_chat = results.iter().position(|e| matches!(e.target, Target::Chat(_)));

        let mut list = div()
            .id("palette_list")
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(vh * 0.58))
            .overflow_y_scroll()
            .track_scroll(&self.palette_scroll)
            .py(px(6.));
        if results.is_empty() {
            list = list.child(div().px(px(24.)).py(px(40.)).text_center().text_size(px(13.)).text_color(p.ink_faint).child(format!("No results for \u{201c}{query}\u{201d}")));
        }
        for (i, e) in results.iter().enumerate() {
            let on = i == active;
            let chat = matches!(e.target, Target::Chat(_));
            let mut item = div().flex().flex_col();
            if i == 0 && !chat {
                item = item.child(heading("Actions").pt(px(8.)));
            }
            if Some(i) == first_chat {
                item = item.child(heading("Recent chats").when(i > 0, |d| d.pt(px(12.)).mt(px(6.)).border_t_1().border_color(p.line)));
            }
            let (icon, hint) = match &e.target {
                Target::Chat(_) => (IconName::MessageCircle, None),
                Target::Action(a) => match a {
                    Action::NewChat => (IconName::SquarePen, Some(crate::shortcuts::hint(crate::shortcuts::NEW_CHAT))),
                    Action::Settings => (IconName::Settings, Some(crate::shortcuts::hint(crate::shortcuts::SETTINGS))),
                    Action::Models | Action::Memory => (IconName::Brain, None),
                    Action::Usage => (IconName::ChartColumn, None),
                    Action::Connectors => (IconName::Plug, None),
                    Action::Skills => (IconName::BookOpen, None),
                    Action::Plan => (IconName::CreditCard, None),
                    Action::Projects => (IconName::FolderOpen, None),
                },
            };
            let label = if chat && e.label.trim().is_empty() { "Untitled conversation".to_string() } else { e.label.clone() };
            let mut words = div().flex().flex_col().flex_1().min_w(px(0.)).child(if chat { marked(&label, 13.5, p.ink) } else { div().truncate().text_size(px(13.5)).text_color(p.ink).child(label).into_any_element() });
            if chat && !e.detail.is_empty() {
                words = words.child(marked(&e.detail, 11.5, p.ink_faint));
            }
            let entry = e.clone();
            let row = div()
                .id(SharedString::from(format!("palette_row_{i}")))
                .flex()
                .items_start()
                .gap(px(12.))
                .px(px(16.))
                .py(px(10.))
                .cursor_pointer()
                .when(on, |d| d.bg(alpha(p.accent, 0.08)))
                .on_hover(cx.listener(move |this, hovered: &bool, _w, cx| {
                    if *hovered && this.palette_index != i {
                        this.palette_index = i;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, w, cx| this.palette_pick(entry.clone(), w, cx)))
                .child(div().flex_none().mt(px(2.)).child(widgets::icon(icon, if on { p.accent } else { p.ink_muted }, 16.)))
                .child(words)
                .children(hint.map(|h| kbd(h, 10.)))
                .when(chat, |d| d.child(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child(crate::palette::bucket(e.updated_at, now))))
                .when(on, |d| d.child(div().flex_none().mt(px(2.)).child(widgets::icon(IconName::CornerDownLeft, p.ink_muted, 14.))));
            list = list.child(item.child(row));
        }

        let clear = (!query.is_empty()).then(|| {
            div()
                .id("palette_clear")
                .flex_none()
                .p(px(2.))
                .rounded(px(6.))
                .cursor_pointer()
                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                    this.palette_input.update(cx, |st, cx| {
                        st.set_value("", window, cx);
                        st.focus(window, cx);
                    });
                    this.palette_index = 0;
                    cx.notify();
                }))
                .child(widgets::icon(IconName::X, p.ink_faint, 14.))
        });
        let footer = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(p.line)
            .text_size(px(11.))
            .text_color(p.ink_faint)
            .child(div().flex().items_center().gap(px(4.)).child(kbd("↑↓".into(), 10.)).child("navigate"))
            .child(div().flex().items_center().gap(px(4.)).child(kbd("↵".into(), 10.)).child("select"))
            .child(div().flex_1())
            .child(div().flex().items_center().gap(px(4.)).child(kbd(crate::shortcuts::hint(crate::shortcuts::SEARCH), 10.)).child("to open"));

        let card = div()
            .w_full()
            .max_w(px(640.))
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
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(widgets::icon(IconName::Command, p.ink_faint, 18.))
                    .child(
                        div().flex_1().text_size(px(15.)).child(
                            Input::new(&self.palette_input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .cleanable(false)
                                .text_size(px(15.)),
                        ),
                    )
                    .children(clear)
                    .child(kbd("ESC".into(), 10.5)),
            )
            .child(list)
            .child(footer);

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
                    .pt(px(vh * 0.08))
                    .child(card.with_animation(
                        "palette_in",
                        Animation::new(super::motion::DUR_FADE).with_easing(super::motion::ease_smooth),
                        |el, t| el.relative().top(px(2. * (1. - t))),
                    )),
            )
            // The dim and the card fade in together, as the web app's search does.
            .with_animation("palette_fade", Animation::new(super::motion::DUR_FADE).with_easing(super::motion::ease_smooth), |el, t| el.opacity(t))
            .into_any_element()
    }
}
