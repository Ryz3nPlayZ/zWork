//! Ctrl/Cmd+K quick search: type, arrow keys, Enter to jump. Esc or a click
//! outside closes it. The list itself comes from `crate::palette`; what was said in the
//! chats comes from the engine a moment later.

use std::sync::Mutex;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Root, SettingsTab, View};
use crate::palette::{self, Action, Entry, Target};
use crate::ui::views::alpha;
use crate::ui::widgets;

/// The engine's answer: what was searched, then (chat id, a piece of the message).
static SAID: Mutex<(String, Vec<(String, String)>)> = Mutex::new((String::new(), Vec::new()));

fn said_for(q: &str) -> Vec<(String, String)> {
    let said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.0 == q { said.1.clone() } else { Vec::new() }
}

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
        let q = self.palette_input.read(cx).value().trim().to_string();
        let open = self.active_chat_id.as_deref().filter(|_| self.view == View::Chat);
        palette::results(&self.chat_summaries, &said_for(&q), open, crate::ui::views::finance_visible(self), &q)
    }

    /// Asks the engine once the typing pauses; names and last messages are matched at once.
    fn palette_ask(&mut self, cx: &mut Context<Self>) {
        let q = self.palette_input.read(cx).value().trim().to_string();
        if q.chars().count() < 2 {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = this.update(cx, |this, cx| {
                if !this.palette_open || this.palette_input.read(cx).value().trim() != q {
                    return;
                }
                this.extras_run(cx, move |api, _ping| async move {
                    let found = api.get(&format!("/api/chats/search?q={}", crate::api::urlencode(&q))).await.ok();
                    let hit = |c: &serde_json::Value| Some((c["id"].as_str()?.to_string(), c["excerpt"].as_str().unwrap_or_default().to_string()));
                    let hits = found.as_ref().and_then(|v| v["chats"].as_array()).map(|l| l.iter().filter_map(hit).collect());
                    *SAID.lock().unwrap_or_else(|e| e.into_inner()) = (q, hits.unwrap_or_default());
                });
            });
        })
        .detach();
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
                let place = match a {
                    Action::Home => Some(View::Today),
                    Action::Motes => Some(View::Motes),
                    Action::Inbox => Some(View::Inbox),
                    Action::Notes => Some(View::Notes),
                    Action::Meetings => Some(View::Meetings),
                    Action::Scheduled => Some(View::Scheduled),
                    Action::Crew => Some(View::Crew),
                    Action::Finance => Some(View::Finance),
                    Action::Projects => Some(View::Projects),
                    _ => None,
                };
                if let Some(view) = place {
                    self.open_view(view, window, cx);
                } else {
                    let tab = match a {
                        Action::Models => SettingsTab::Models,
                        Action::Memory => SettingsTab::Memory,
                        Action::Usage => SettingsTab::Usage,
                        Action::Connectors => SettingsTab::Connectors,
                        Action::Skills => SettingsTab::Skills,
                        Action::Keys => SettingsTab::Keys,
                        Action::Help => SettingsTab::About,
                        _ => SettingsTab::General,
                    };
                    self.open_view(View::Settings, window, cx);
                    self.open_settings_tab(tab, cx);
                }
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
                this.palette_ask(cx);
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

    /// React's SearchModal: the field, chats and places with the typed words marked, and the
    /// row that Enter opens.
    pub(crate) fn render_palette(&self, pane_left: f32, seam: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let results = self.palette_results(cx);
        let query = self.palette_input.read(cx).value().trim().to_string();
        let words = palette::words(&query);
        let active = self.palette_index.min(results.len().saturating_sub(1));
        let now = chrono::Local::now();
        let vh = window.viewport_size().height.as_f32();
        let marked = |text: &str, size: f32, color: Rgba| {
            let marks = palette::matches(text, &words).into_iter().map(|r| {
                (r, HighlightStyle { color: Some(p.ink.into()), background_color: Some(alpha(p.accent, 0.25).into()), ..Default::default() })
            });
            div().truncate().text_size(px(size)).text_color(color).child(StyledText::new(text.to_string()).with_highlights(marks))
        };
        let is_chat = |e: &Entry| matches!(e.target, Target::Chat(_));

        let mut list = div()
            .id("palette_list")
            .flex()
            .flex_col()
            .w_full()
            .max_h(px((vh * 0.76 - 60.).max(120.)))
            .overflow_y_scroll()
            .track_scroll(&self.palette_scroll)
            .p(px(6.));
        if results.is_empty() {
            list = list.child(
                div().flex().justify_center().gap(px(4.)).px(px(16.)).py(px(40.)).text_size(px(13.)).text_color(p.ink_muted).child("Nothing found for").child(div().max_w(px(380.)).truncate().text_color(p.ink).child(query.clone())),
            );
        }
        for (i, e) in results.iter().enumerate() {
            let on = i == active;
            let chat = is_chat(e);
            let mut item = div().flex().flex_col();
            if i == 0 || is_chat(&results[i - 1]) != chat {
                let name = if !chat { "Go to" } else if words.is_empty() { "Recent chats" } else { "Chats" };
                item = item.child(div().px(px(10.)).pt(px(10.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink_muted).child(name));
            }
            let (icon, hint) = match &e.target {
                Target::Chat(_) => (IconName::MessageSquare, None),
                Target::Action(a) => match a {
                    Action::NewChat => (IconName::SquarePen, Some(crate::shortcuts::hint(crate::shortcuts::NEW_CHAT))),
                    Action::Settings => (IconName::Settings, Some(crate::shortcuts::hint(crate::shortcuts::SETTINGS))),
                    Action::Home => (IconName::House, None),
                    Action::Motes => (IconName::Sparkles, None),
                    Action::Inbox => (IconName::Inbox, None),
                    Action::Notes => (IconName::NotebookPen, None),
                    Action::Meetings => (IconName::AudioLines, None),
                    Action::Scheduled => (IconName::Clock, None),
                    Action::Crew => (IconName::Bot, None),
                    Action::Finance => (IconName::ChartLine, None),
                    Action::Projects => (IconName::FolderOpen, None),
                    Action::Models => (IconName::Cpu, None),
                    Action::Memory => (IconName::Brain, None),
                    Action::Connectors => (IconName::Plug, None),
                    Action::Skills => (IconName::BookOpen, None),
                    Action::Usage => (IconName::ChartColumn, None),
                    Action::Keys => (IconName::Keyboard, None),
                    Action::Help => (IconName::LifeBuoy, None),
                },
            };
            // Muted text is too pale on the highlight.
            let quiet = if on { p.ink } else { p.ink_muted };
            let side = |text: String| div().flex_none().text_size(px(11.5)).text_color(quiet).child(text);
            let entry = e.clone();
            let row = div()
                .id(SharedString::from(format!("palette_row_{i}")))
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(36.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(10.))
                .cursor_pointer()
                .when(on, |d| d.bg(p.overlay_hover))
                // Move, not enter: the list scrolling under a still pointer isn't a choice.
                .on_mouse_move(cx.listener(move |this, _ev: &MouseMoveEvent, _w, cx| {
                    if this.palette_index != i {
                        this.palette_index = i;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, w, cx| this.palette_pick(entry.clone(), w, cx)))
                .child(div().flex_none().child(widgets::icon(icon, p.ink_muted, 16.)))
                .child(
                    div().flex().flex_col().flex_1().min_w(px(0.)).child(marked(&e.label, 13.5, p.ink)).when(!e.detail.is_empty(), |d| d.child(marked(&e.detail, 11.5, quiet))),
                )
                .children(hint.map(side))
                .when(chat, |d| d.child(side(palette::bucket(e.updated_at, now).to_string())))
                .when(on, |d| d.child(div().flex_none().child(widgets::icon(IconName::CornerDownLeft, p.ink_muted, 14.))));
            list = list.child(item.child(row));
        }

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
                    .py(px(10.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(widgets::icon(IconName::Search, p.ink_muted, 16.))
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
                    .child(widgets::icon_button("palette_close", IconName::X, &p, false, cx, |this, window, cx| this.close_palette(window, cx))),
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
