//! "@" in the message box of a group chat: a small menu of who's in it. Arrow
//! keys and Enter (or Tab) pick, Escape closes, a click picks. Typing a name by
//! hand works the same without it. Mirrors the React `crew/MentionPicker`.

use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp, TextareaState};

use super::*;
use crate::model::UiChat;

/// Tallest the menu gets when there's room above the message box.
const MENU_MAX: f32 = 240.;
/// The chat's header, which the menu stays below.
const HEADER: f32 = 52.;

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Person {
    pub name: String,
    pub avatar: String,
    pub color: String,
}

fn first_word(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or("")
}

/// What goes after "@" for this person: their first name, or the full name when two share it.
fn mention_name(who: usize, all: &[Person]) -> String {
    let name = all[who].name.trim();
    let first = first_word(name);
    let shared = all.iter().enumerate().any(|(i, m)| i != who && first_word(&m.name).to_lowercase() == first.to_lowercase());
    if shared { name } else { first }.to_string()
}

/// The "@partial" right before the cursor: where it starts (in bytes) and what follows the "@".
fn find_mention(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = text.get(..cursor)?;
    let query_len: usize = before.chars().rev().take_while(|c| c.is_alphanumeric() || "_-".contains(*c)).map(char::len_utf8).sum();
    let (head, query) = before.split_at(before.len() - query_len);
    let lead = head.strip_suffix('@')?;
    (lead.is_empty() || lead.ends_with(char::is_whitespace)).then_some((lead.len(), query))
}

/// Who fits what was typed: a name, or any word of it, starting with it. First names come first.
fn matching(all: &[Person], query: &str) -> Vec<usize> {
    let q = query.to_lowercase();
    let starts = |i: &usize, first_only: bool| {
        let name = all[*i].name.to_lowercase();
        let mut words = name.split_whitespace();
        if first_only { words.next().is_some_and(|w| w.starts_with(&q)) } else { words.any(|w| w.starts_with(&q)) }
    };
    let (mut first, rest): (Vec<usize>, Vec<usize>) = (0..all.len()).partition(|i| starts(i, true));
    first.extend(rest.into_iter().filter(|i| starts(i, false)));
    first
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Default)]
struct State {
    active: usize,
    /// The "@partial" the highlight belongs to; another one starts at the top again.
    of: (usize, String),
    /// Escape was pressed for the "@" that starts here.
    closed: Option<usize>,
    /// Where the message box's text starts and ends, measured as it was last drawn.
    top: f32,
    bottom: f32,
    scroll: ScrollHandle,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { top: MENU_MAX + HEADER, ..State::default() });
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// The open menu: where the "@" is, where the cursor is, everyone, and who fits.
struct Open {
    start: usize,
    cursor: usize,
    all: Vec<Person>,
    matches: Vec<usize>,
}

/// Remembers where the message box is, so the menu above it never runs off the window.
pub(crate) fn measure_box() -> impl IntoElement {
    canvas(
        |bounds, _w, _cx| with(|s| (s.top, s.bottom) = (bounds.top().as_f32(), bounds.bottom().as_f32())),
        |_, _, _, _| {},
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
}

/// The room for a menu between the chat's header and the message box, at most `max`.
pub(super) fn menu_room(max: f32) -> f32 {
    with(|s| s.top - HEADER - 8.).min(max).max(80.)
}

/// The room for a menu hanging from a button in the message box's bottom row: up to the
/// window's top, or down to its bottom edge.
pub(crate) fn button_menu_room(below: bool, window_height: f32) -> f32 {
    /// The buttons sit right under the text. 8px to the button, 8px to the window's edge.
    const BUTTONS: f32 = 44.;
    const GAPS: f32 = 16.;
    with(|s| if below { window_height - s.bottom - BUTTONS - GAPS } else { s.bottom - GAPS })
}

/// Sends the keys an open "/" or "@" menu uses to that menu. The message box gets them as
/// actions, not as key presses, so that is where they have to be caught.
pub(crate) fn composer_menu_keys(el: Div, cx: &mut Context<Root>) -> Div {
    fn on<A: Action>(el: Div, cx: &mut Context<Root>, key: impl Fn(&A) -> Option<&'static str> + 'static) -> Div {
        el.capture_action(cx.listener(move |this, action: &A, window, cx| {
            if key(action).is_some_and(|k| this.slash_handle_key(k, window, cx) || this.mention_key(k, window, cx)) {
                cx.stop_propagation();
            }
        }))
    }
    let el = on(el, cx, |_: &MoveDown| Some("down"));
    let el = on(el, cx, |_: &MoveUp| Some("up"));
    let el = on(el, cx, |_: &IndentInline| Some("tab"));
    let el = on(el, cx, |_: &Escape| Some("escape"));
    on(el, cx, |e: &Enter| (!e.secondary && !e.shift).then_some("enter"))
}

impl Root {
    fn mention_now(&self, cx: &App) -> Option<Open> {
        let chat = self.group_here()?;
        let state: &TextareaState = self.composer.read(cx);
        let (text, cursor) = (state.value(), state.cursor());
        let Some((start, query)) = find_mention(&text, cursor) else {
            with(|s| s.closed = None);
            return None;
        };
        let closed = with(|s| {
            if s.of != (start, query.to_string()) {
                s.of = (start, query.to_string());
                s.active = 0;
                s.scroll.scroll_to_item(0);
            }
            s.closed == Some(start)
        });
        if closed {
            return None;
        }
        let all = self.group_people(chat);
        let matches = matching(&all, query);
        (!matches.is_empty()).then_some(Open { start, cursor, all, matches })
    }

    pub(crate) fn mention_open(&self, cx: &App) -> bool {
        self.mention_now(cx).is_some()
    }

    /// Keys while the menu is open. True when the key was for the menu, not the message box.
    fn mention_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.mention_now(cx) else { return false };
        let n = open.matches.len();
        match key {
            "down" | "up" => with(|s| {
                s.active = (s.active.min(n - 1) + if key == "down" { 1 } else { n - 1 }) % n;
                s.scroll.scroll_to_item(s.active);
            }),
            "escape" => with(|s| s.closed = Some(open.start)),
            _ => self.mention_pick(open.matches[with(|s| s.active).min(n - 1)], window, cx),
        }
        cx.notify();
        true
    }

    fn mention_pick(&mut self, who: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.mention_now(cx).filter(|o| who < o.all.len()) else { return };
        let text = self.composer.read(cx).value().to_string();
        let insert = format!("@{} ", mention_name(who, &open.all));
        let (next, cursor) = crate::slash::apply_selection(&text, open.start, open.cursor, &insert);
        self.composer.update(cx, |state, cx| {
            state.set_value(next, window, cx);
            state.set_selected_range(cursor..cursor, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn render_mention_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.mention_now(cx)?;
        let p = self.palette;
        let (active, scroll) = with(|s| (s.active.min(open.matches.len() - 1), s.scroll.clone()));
        let mut list = div()
            .id("mention_list")
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(menu_room(MENU_MAX)))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .p(px(4.));
        for (row, &who) in open.matches.iter().enumerate() {
            let person = &open.all[who];
            list = list.child(
                div()
                    .id(("mention", row))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .when(row == active, |d| d.bg(p.overlay_selected))
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |_this, _ev: &MouseMoveEvent, _w, cx| {
                        if with(|s| std::mem::replace(&mut s.active, row)) != row {
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| this.mention_pick(who, window, cx)))
                    .child(if person.color.is_empty() {
                        widgets::person_avatar(&super::crew::initials(&person.name), 24., &p)
                    } else {
                        crate::ui::crew_face::crew_face(&person.avatar, &person.color, 24.).into_any_element()
                    })
                    .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(person.name.clone())),
            );
        }
        let panel = div()
            .w(px(280.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow(crate::ui::chat::shadow_pop(&p))
            .overflow_hidden()
            .child(list);
        Some(
            div()
                .id("mention_menu")
                .absolute()
                .left(px(12.))
                .bottom(relative(1.0))
                .pb(px(8.))
                // Keep the cursor in the message box.
                .on_mouse_down(MouseButton::Left, |_ev: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                // React's `menu-in`: 260ms on the snap curve (it can't scale here, so it rises 4px).
                .child(panel.with_animation("mention_menu_in", Animation::new(crate::ui::motion::DUR_MENU).with_easing(crate::ui::motion::ease_snap), |el, t| {
                    el.relative().top(px(4. * (1. - t))).opacity(t)
                }))
                .into_any_element(),
        )
    }

    /// The group chat on screen, if that's what is open.
    pub(super) fn group_here(&self) -> Option<&UiChat> {
        let key = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k))?;
        self.chats.get(&key).filter(|c| self.view == View::Chat && super::crew_extras::is_group(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn people(names: &[&str]) -> Vec<Person> {
        names.iter().map(|n| Person { name: n.to_string(), ..Default::default() }).collect()
    }

    #[test]
    fn finds_the_name_being_typed() {
        assert_eq!(find_mention("@", 1), Some((0, "")));
        assert_eq!(find_mention("hey @Zoë", 9), Some((4, "Zoë")));
        assert_eq!(find_mention("hey @max can", 8), Some((4, "max")));
        assert_eq!(find_mention("one\n@m", 6), Some((4, "m")));
        // An email address, a finished name, and a cursor in the middle of a letter.
        assert_eq!(find_mention("sam@max", 7), None);
        assert_eq!(find_mention("@max ", 5), None);
        assert_eq!(find_mention("@ë", 2), None);
    }

    #[test]
    fn first_names_come_before_other_words() {
        let all = people(&["Penny Lane", "Lana", "Max"]);
        assert_eq!(matching(&all, ""), [0, 1, 2]);
        assert_eq!(matching(&all, "LA"), [1, 0]);
        assert!(matching(&all, "zed").is_empty());
    }

    #[test]
    fn a_shared_first_name_needs_the_full_name() {
        let all = people(&["Sam Reed", "sam Okafor", "Bartholomew Featherstonehaugh"]);
        assert_eq!(mention_name(0, &all), "Sam Reed");
        assert_eq!(mention_name(2, &all), "Bartholomew");
    }
}
