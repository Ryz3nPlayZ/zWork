//! What a group chat adds while it's open: who is replying (typing dots), Stop,
//! and the people in it (invite by link, remove, leave). Mirrors the React
//! `components/crew` (GroupThread, GroupPeople, GroupMembersSheet).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use gpui_kit::component::tooltip::Tooltip;

use super::crew::{answer_error, group_busy, initials, member_name};
use super::crew_extras::{face, ROOM_PREFIX};
use super::mention::Person;
use super::*;
use crate::model::{Role, UiChat, UiMessage};

pub(super) const LEAVE_KEY: &str = "group.leave";
const FAILED: &str = "zWork couldn't do that. Try again.";

#[derive(Clone, Debug, Default, PartialEq)]
struct Live {
    /// Crew ids of the members writing right now.
    replying: Vec<String>,
    /// Someone is writing, or a message waits its turn.
    busy: bool,
}

/// The invite part of the Members menu, for one chat.
#[derive(Clone, Default)]
struct Invite {
    chat: String,
    link: Option<String>,
    busy: bool,
    copied: bool,
    error: Option<String>,
}

#[derive(Default)]
struct State {
    live: HashMap<String, Live>,
    /// Chats shared with other people, by chat id: `{ me, room: { members } }`.
    rooms: HashMap<String, Value>,
    invite: Invite,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

thread_local! {
    static MENU_SCROLL: ScrollHandle = ScrollHandle::new();
}

/// The Members menu's scroll. While it asks about leaving, the question at its end stays in view.
pub(super) fn menu_scroll() -> ScrollHandle {
    MENU_SCROLL.with(|h| {
        if ui_expanded(LEAVE_KEY) {
            h.scroll_to_bottom();
        }
        h.clone()
    })
}

fn live_of(chat: &Value) -> Live {
    let replying = chat.get("replying").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    Live { replying, busy: group_busy(chat) }
}

/// A member's reply with nothing in it to show yet.
pub(crate) fn is_blank(m: &UiMessage) -> bool {
    m.role == Role::Assistant && m.speaker.is_some() && m.text.trim().is_empty() && m.tools.is_empty() && m.thinking.trim().is_empty() && m.error.is_none()
}

/// Who still needs dots: once a member's words are on screen, those show the progress. Looks past
/// messages sent while they write; a reply gets its (empty) row as soon as it starts.
fn typing<'a>(chat: &UiChat, replying: &'a [String]) -> Vec<&'a String> {
    let shown = chat.messages.iter().rfind(|m| m.role == Role::Assistant).filter(|m| !is_blank(m)).and_then(|m| m.speaker.as_deref());
    replying.iter().filter(|id| Some(id.as_str()) != shown).collect()
}

/// Remembers who is replying, from the chat as the backend just sent it.
pub(crate) fn note_live(key: &str, chat: &Value) {
    let live = live_of(chat);
    with(|s| if live.busy { s.live.insert(key.to_string(), live) } else { s.live.remove(key) });
}

/// The chat isn't followed any more.
pub(super) fn forget_live(key: &str) {
    with(|s| s.live.remove(key));
}

/// Which chats are shared with other people, and who is in them. Asked at start and after a change.
pub(crate) async fn load_rooms(api: &crate::api::Api) {
    if let Ok(v) = api.get("/api/rooms").await {
        set_rooms(&v);
    }
}

pub(super) fn set_rooms(v: &Value) {
    let rooms = v.get("rooms").and_then(Value::as_array).into_iter().flatten().map(|r| (s(r, "chat_id"), r.clone())).collect();
    with(|s| s.rooms = rooms);
}

pub(super) fn is_room(chat_id: &str) -> bool {
    with(|s| s.rooms.contains_key(chat_id))
}

/// Someone in a shared chat: (user id, name, is me, started the group).
fn room_people(room: &Value) -> Vec<(String, String, bool, bool)> {
    let me = s(room, "me");
    let list = room.get("room").and_then(|r| r.get("members")).and_then(Value::as_array);
    list.into_iter().flatten().map(|m| (s(m, "user_id"), s(m, "name"), s(m, "user_id") == me, m.get("is_owner").and_then(Value::as_bool).unwrap_or(false))).collect()
}

async fn room_call(api: &crate::api::Api, path: String, body: Value) -> Result<Value, String> {
    match api.post(&path, body).await {
        Ok(v) => answer_error(&v).map_or(Ok(v), Err),
        Err(e) => Err(api_error_text(&e)),
    }
}

/// Three dots that brighten one after the other.
fn dots(id: &str, p: &Palette) -> Div {
    let ink = p.ink_muted;
    div().flex().items_center().gap(px(4.)).children((0..3).map(|i| {
        div().size(px(6.)).rounded_full().bg(ink).with_animation(
            SharedString::from(format!("typing_{id}_{i}")),
            // The wave below is already smooth, so time runs evenly.
            Animation::new(Duration::from_millis(1200)).repeat().with_easing(|t| t),
            move |d: Div, t| {
                let t = (t - i as f32 * 0.133).rem_euclid(1.);
                d.opacity(0.3 + 0.7 * (0.5 - 0.5 * (t * std::f32::consts::TAU).cos()))
            },
        )
    }))
}

impl Root {
    /// Everyone who can be named with "@" here: the crew, then the people and crew on other computers.
    pub(super) fn group_people(&self, chat: &UiChat) -> Vec<Person> {
        let crew = chat.crew_ids.iter().filter_map(|id| self.crew_members.iter().find(|m| s(m, "id") == *id));
        let mut all: Vec<Person> = crew.map(|m| Person { name: s(m, "name"), color: s(m, "color") }).collect();
        let room = with(|s| chat.server_id.as_ref().and_then(|id| s.rooms.get(id).cloned()));
        let there = room.iter().flat_map(room_people).filter(|(_, _, me, _)| !me).map(|(_, name, ..)| name);
        let wrote = chat.messages.iter().filter_map(|m| m.speaker.as_deref()?.strip_prefix(ROOM_PREFIX)).map(str::to_string);
        let mut others: Vec<Person> = Vec::new();
        for name in there.chain(wrote) {
            if !name.trim().is_empty() && !others.iter().any(|o| o.name == name) {
                others.push(Person { name, color: String::new() });
            }
        }
        all.append(&mut others);
        all
    }

    /// Members who are writing and have no words on screen yet: their name and a bubble of dots.
    pub(crate) fn render_typing(&self, chat_key: &str, chat: &UiChat) -> Vec<AnyElement> {
        let Some(live) = with(|s| s.live.get(chat_key).cloned()) else { return Vec::new() };
        let p = self.palette;
        typing(chat, &live.replying)
            .into_iter()
            .filter_map(|id| {
                let name = member_name(&self.crew_members, id)?;
                let color = self.crew_members.iter().find(|m| s(m, "id") == *id).map(|m| s(m, "color")).unwrap_or_default();
                let tint = super::crew::hex_color(&color).unwrap_or(p.ink_muted);
                let bubble = div()
                    .flex()
                    .items_center()
                    .h(px(34.))
                    .px(px(14.))
                    .rounded(px(18.))
                    .border_1()
                    .bg(lerp_color(p.paper_raised, tint, 0.13))
                    .border_color(lerp_color(p.line, tint, 0.30))
                    .child(dots(id, &p));
                let row = div().flex().items_start().gap(px(12.)).w_full().child(face(&name, &color, 28., &p)).child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(4.))
                        .min_w(px(0.))
                        .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.ink_muted).child(name))
                        .child(bubble),
                );
                Some(fade_in(row, SharedString::from(format!("typing_in_{id}")), 200, 4.).into_any_element())
            })
            .collect()
    }

    /// Ends the replies being written and drops the ones still waiting. What's written stays.
    fn group_stop(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(sid) = self.server_key(key) else { return };
        forget_live(key);
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            if api.post(&format!("/api/chats/{sid}/group/stop"), json!({})).await.is_err() {
                let _ = tx.send(AppEvent::Toast("Couldn't stop the reply. Try again.".into())).await;
            }
        });
        // Asked again right away, so the chat shows where it stopped.
        self.group_watch(key.to_string(), cx);
        cx.notify();
    }

    /// A group stays open for typing while members reply, so Stop sits next to Send.
    pub(crate) fn render_group_stop(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let key = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)).filter(|k| self.group_here().is_some() && with(|s| s.live.contains_key(k)))?;
        let p = self.palette;
        Some(
            div()
                .id("group_stop")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(32.))
                .rounded_full()
                .bg(p.paper_sunken)
                .cursor_pointer()
                .active(|s| s.opacity(0.8))
                .hover(move |s| s.bg(p.overlay_hover))
                .tooltip(|window, cx| Tooltip::new("Stop reply").build(window, cx))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.group_stop(&key, cx)))
                .child(widgets::icon(IconName::Square, p.ink, 12.))
                .into_any_element(),
        )
    }

    // -----------------------------------------------------------------------
    // People
    // -----------------------------------------------------------------------

    /// The menu opened: look again at who is in the group, and drop a link made for another chat.
    pub(crate) fn group_people_open(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        with(|s| {
            if s.invite.chat != chat_id {
                s.invite = Invite { chat: chat_id.to_string(), ..Invite::default() };
            }
        });
        ui_set_expanded(LEAVE_KEY, false);
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            load_rooms(&api).await;
            let _ = tx.send(()).await;
        });
        self.notify_when_done(rx, cx);
    }

    /// Runs a change to the group, then shows the chat and its people as they are now.
    fn group_people_call(&mut self, key: &str, path: String, body: Value, cx: &mut Context<Self>) {
        let Some(sid) = self.server_key(key) else { return };
        with(|s| s.invite = Invite { chat: sid.clone(), link: s.invite.link.take(), busy: true, ..Invite::default() });
        cx.notify();
        let (api, events, chat_key) = (self.api.clone(), self.tx.clone(), key.to_string());
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let r = room_call(&api, path, body).await;
            if r.is_ok() {
                load_rooms(&api).await;
                if let Ok(chat) = api.get_chat(&sid).await {
                    let _ = events.send(AppEvent::ChatLoaded { key: chat_key, chat }).await;
                }
            }
            with(|s| {
                // Another chat's menu may be open by now.
                if s.invite.chat == sid {
                    s.invite.busy = false;
                    match r {
                        // Leaving drops the link: a fresh one is asked for next time.
                        Ok(_) if !s.rooms.contains_key(&sid) => s.invite.link = None,
                        Ok(v) => s.invite.link = v.get("link").and_then(Value::as_str).map(str::to_string).or(s.invite.link.take()),
                        Err(e) => s.invite.error = Some(if e.is_empty() { FAILED.into() } else { e }),
                    }
                }
            });
            let _ = tx.send(()).await;
        });
        self.notify_when_done(rx, cx);
    }

    fn invite_make(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(sid) = self.server_key(key) {
            self.group_people_call(key, "/api/rooms/share".into(), json!({ "chat_id": sid }), cx);
        }
    }

    fn invite_copy(&mut self, link: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        with(|s| s.invite.copied = true);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1600)).await;
            with(|s| s.invite.copied = false);
            let _ = this.update(cx, |_root, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    /// How many people on other computers are in this chat.
    pub(super) fn group_others(&self, chat: &UiChat) -> usize {
        with(|s| chat.server_id.as_ref().and_then(|id| s.rooms.get(id)).map_or(0, |r| room_people(r).iter().filter(|(_, _, me, _)| !me).count()))
    }

    /// The Members menu's first part: who's here, and an invite link to copy.
    pub(super) fn render_people(&self, key: &str, chat: &UiChat, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = chat.server_id.clone().unwrap_or_default();
        let (room, invite) = with(|s| (s.rooms.get(&id).cloned(), if s.invite.chat == id { s.invite.clone() } else { Invite::default() }));
        let note = |text: &'static str| div().text_size(px(12.)).line_height(px(17.)).text_color(p.ink_soft).child(text);
        let mut col = div().flex().flex_col().gap(px(8.)).child(widgets::section_label("People", &p));
        let people = room.as_ref().map(room_people).unwrap_or_default();
        let i_started = people.iter().any(|(_, _, me, owner)| *me && *owner);
        for (i, (user, name, me, owner)) in people.into_iter().enumerate() {
            let mut row = div().flex().flex_wrap().items_center().gap(px(8.)).child(widgets::member_avatar(None, &initials(&name), 24., &p)).child(
                div()
                    .flex_1()
                    .min_w(px(90.))
                    .child(div().truncate().text_size(px(13.)).text_color(p.ink).child(if me { format!("{name} (you)") } else { name.clone() }))
                    .when(owner, |d| d.child(div().text_size(px(11.5)).text_color(p.ink_muted).child("Started the group"))),
            );
            if i_started && !me {
                let (key, path) = (key.to_string(), format!("/api/rooms/{id}/remove"));
                let body = json!({ "user_id": user, "name": name });
                row = row.children(confirm_action_button(format!("room_rm_{i}"), format!("room.rm.{user}"), "Remove", "Yes, remove", &p, cx, move |this, _w, cx| {
                    this.group_people_call(&key, path.clone(), body.clone(), cx)
                }));
            }
            col = col.child(row);
        }
        col = match invite.link {
            Some(link) => {
                let copy = link.clone();
                let (icon, label) = if invite.copied { (IconName::Check, "Copied") } else { (IconName::Copy, "Copy link") };
                col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .px(px(8.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(p.line)
                                .bg(p.paper)
                                .truncate()
                                .text_size(px(12.))
                                .text_color(p.ink)
                                .child(link),
                        )
                        .child(vbtn("invite_copy", Some(icon), label, VBtn::Primary, false, &p, cx, move |this, _w, cx| this.invite_copy(copy.clone(), cx))),
                )
                .child(note("Anyone with this link can join for 7 days. They'll see messages sent from now on, not the ones before."))
            }
            None => {
                let k = key.to_string();
                let label = if invite.busy { "Making a link…" } else { "Invite people" };
                col.child(div().flex().child(vbtn("invite_make", Some(IconName::UserPlus), label, VBtn::Secondary, invite.busy, &p, cx, move |this, _w, cx| this.invite_make(&k, cx))))
                    .when(room.is_none(), |d| d.child(note("Send a link to other zWork users so they can chat here too.")))
            }
        };
        col.when(room.is_some(), |d| {
            d.child(note("Messages are end-to-end encrypted, so zWork can't read them. Anyone with the invite link can, so send it only to people you trust."))
        })
        .when_some(invite.error, |d, e| d.child(div().text_size(px(12.)).text_color(p.error_text()).child(e)))
        .into_any_element()
    }

    /// The Members menu's last part, in a shared chat.
    pub(super) fn render_leave(&self, key: &str, chat: &UiChat, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = chat.server_id.clone().filter(|id| is_room(id))?;
        let p = self.palette;
        let key = key.to_string();
        let buttons = confirm_action_button("group_leave".into(), LEAVE_KEY.into(), "Leave group", "Yes, leave", &p, cx, move |this, _w, cx| {
            this.group_people_call(&key, format!("/api/rooms/{id}/leave"), json!({}), cx)
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when(ui_expanded(LEAVE_KEY), |d| {
                    d.child(div().text_size(px(12.)).line_height(px(17.)).text_color(p.ink).child("You'll stop getting new messages. What's already here stays on this computer."))
                })
                .child(div().flex().gap(px(6.)).children(buttons))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn dots_show_until_the_words_do() {
        let chat = |messages: Value| UiChat::from_json(&json!({ "id": "c", "messages": messages }));
        let who = ["ada".to_string(), "max".to_string()];
        let asked = chat(json!([{ "id": "1", "role": "user", "content": "hi" }]));
        assert_eq!(typing(&asked, &who), ["ada", "max"]);
        let begun = chat(json!([{ "id": "2", "role": "assistant", "speaker": "ada", "content": "" }]));
        assert_eq!(typing(&begun, &who).len(), 2);
        let writing = chat(json!([{ "id": "2", "role": "assistant", "speaker": "ada", "content": "Sure" }]));
        assert_eq!(typing(&writing, &who), ["max"]);
        // Something you send meanwhile doesn't bring the dots back.
        let more = chat(json!([{ "id": "2", "role": "assistant", "speaker": "ada", "content": "Sure" }, { "id": "3", "role": "user", "content": "ok" }]));
        assert_eq!(typing(&more, &who), ["max"]);
    }

    #[test]
    fn reads_who_is_replying() {
        let v = json!({ "replying": ["ada"], "group_busy": true });
        assert_eq!(live_of(&v), Live { replying: vec!["ada".into()], busy: true });
        assert_eq!(live_of(&json!({})), Live::default());
    }

    #[test]
    fn knows_me_and_who_started() {
        let room = json!({ "me": "u2", "room": { "members": [{ "user_id": "u1", "name": "Kim", "is_owner": true }, { "user_id": "u2", "name": "Lee" }] } });
        assert_eq!(room_people(&room), [("u1".into(), "Kim".into(), false, true), ("u2".into(), "Lee".into(), true, false)]);
        // Offline: the chat is shared, but nobody can say who's in it.
        assert!(room_people(&json!({ "me": "u2", "room": null })).is_empty());
    }
}
