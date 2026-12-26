//! Crew and group chats. Mirrors the React `components/crew` (CrewPage,
//! CrewEditor, GroupChatDialog, GroupMembersSheet, GroupThread's names).
//!
//! A group chat sends through `/api/chats/{id}/group/send`, which saves the
//! message and queues the answers, so the chat is polled until the members are
//! done. Polling stops when the person leaves the chat.

use std::sync::{LazyLock, Mutex};

use gpui_kit::component::input::TextareaState;

use super::*;
use crate::ui::page::{self, act, ask_button, quoted, Confirm};

/// Up to this many members, so a group chat stays a conversation. Matches the backend.
pub(crate) const GROUP_MAX: usize = 4;
/// Ask for the chat this often while members are replying (in 500ms ticks).
const POLL_TICKS: u32 = 3;
const MENU_KEY: &str = "group.members";

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

/// A loaded chat still has answers on the way.
pub(crate) fn group_busy(chat: &Value) -> bool {
    chat.get("group_busy").and_then(Value::as_bool).unwrap_or(false)
        || chat.get("running").and_then(Value::as_bool).unwrap_or(false)
        || chat.get("replying").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

/// The `error` a route answered with, if any.
pub(crate) fn answer_error(v: &Value) -> Option<String> {
    v.get("error").and_then(Value::as_str).filter(|e| !e.trim().is_empty()).map(str::to_string)
}

pub(crate) fn member_name(crew: &[Value], id: &str) -> Option<String> {
    crew.iter().find(|m| s(m, "id") == id).map(|m| s(m, "name")).filter(|n| !n.trim().is_empty())
}

/// Crew who can still join: not in the group, and only while it has room.
pub(crate) fn addable<'a>(crew: &'a [Value], in_group: &[String]) -> Vec<&'a Value> {
    if in_group.len() >= GROUP_MAX {
        return Vec::new();
    }
    crew.iter().filter(|m| !in_group.contains(&s(m, "id"))).collect()
}

/// Pick or unpick a member for a new group chat (at most `GROUP_MAX`).
pub(crate) fn toggle_pick(picked: &mut Vec<String>, id: &str) {
    if let Some(i) = picked.iter().position(|x| x == id) {
        picked.remove(i);
    } else if picked.len() < GROUP_MAX {
        picked.push(id.to_string());
    }
}

/// A reply's name label shows above the first of a run of replies by the same member.
pub(crate) fn starts_run(prev_speaker: Option<&str>, speaker: Option<&str>) -> bool {
    speaker.is_some() && prev_speaker != speaker
}

/// Is this the first of a run of replies by one member?
fn first_of_run(chat: &crate::model::UiChat, idx: usize) -> bool {
    let reply = |i: usize| chat.messages.get(i).filter(|m| m.role == crate::model::Role::Assistant);
    let speaker = |i: usize| reply(i).and_then(|m| m.speaker.as_deref());
    starts_run(idx.checked_sub(1).and_then(speaker), speaker(idx))
}

/// "#d97757" as a colour; None for anything else.
pub(super) fn hex_color(hex: &str) -> Option<Rgba> {
    let digits = hex.trim().strip_prefix('#').filter(|d| d.len() == 6)?;
    u32::from_str_radix(digits, 16).ok().map(rgb)
}

pub(super) fn initials(name: &str) -> String {
    // "Ada (Lee's crew)" is Ada.
    let name = name.split(" (").next().unwrap_or(name);
    // First and last word, like the sidebar: "Chief of Staff" is CS.
    let words: Vec<&str> = name.split_whitespace().collect();
    let pick = match words.as_slice() {
        [] => vec![],
        [one] => vec![*one],
        [first, .., last] => vec![*first, *last],
    };
    pick.iter().filter_map(|w| w.chars().next()).collect::<String>().to_uppercase()
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Default)]
struct State {
    /// Crew editor: `Some(None)` adds a member, `Some(Some(id))` edits one.
    editing: Option<Option<String>>,
    saving: bool,
    /// The editor's step: Look, Job, Apps.
    step: usize,
    /// A new member was saved: the stage shows them arriving, then closes.
    arrived: bool,
    /// Goes up each time the editor opens, so its entrance plays again.
    opened: u64,
    error: Option<String>,
    /// New group chat dialog: the members picked so far.
    picking: Option<Vec<String>>,
    starting: bool,
    /// The group chat being polled: its latest answer, and whether a request is out.
    polled: Option<(String, Value)>,
    asking: bool,
    /// Sends the backend hasn't saved yet. Until then its copy of the chat lacks the message and looks quiet.
    sending: u32,
    /// Goes up when requests already out have become stale; their answers are dropped.
    round: u64,
}

impl State {
    /// Forget the latest answer and any request still out.
    fn drop_stale(&mut self) {
        self.polled = None;
        self.asking = false;
        self.round += 1;
    }

    fn send_started(&mut self) {
        self.sending += 1;
        self.drop_stale();
    }

    fn send_done(&mut self) {
        self.sending = self.sending.saturating_sub(1);
        self.drop_stale();
    }

    /// Start a refresh: its round, or `None` while a send or another refresh is out.
    fn ask(&mut self) -> Option<u64> {
        if self.sending > 0 || self.asking {
            return None;
        }
        self.asking = true;
        Some(self.round)
    }

    fn answered(&mut self, round: u64, key: String, chat: Option<Value>) {
        if round != self.round {
            return;
        }
        self.asking = false;
        self.polled = chat.map(|v| (key, v));
    }
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What the crew editor shows, for `crew_stage`.
pub(super) struct Editor {
    pub id: Option<String>,
    pub saving: bool,
    pub error: Option<String>,
    pub step: usize,
    pub arrived: bool,
    pub opened: u64,
}

pub(super) fn editor() -> Option<Editor> {
    with(|s| {
        let id = s.editing.clone()?;
        Some(Editor { id, saving: s.saving, error: s.error.clone(), step: s.step, arrived: s.arrived, opened: s.opened })
    })
}

pub(super) fn set_step(step: usize) {
    with(|s| s.step = step);
}

pub(super) fn close_editor() {
    with(|s| {
        s.editing = None;
        s.arrived = false;
    });
}

pub(super) fn editors() -> Option<(Entity<InputState>, Entity<TextareaState>)> {
    EDITORS.with(|e| e.borrow().clone())
}

thread_local! {
    /// Name and instructions editors, made the first time the editor opens.
    static EDITORS: RefCell<Option<(Entity<InputState>, Entity<TextareaState>)>> = const { RefCell::new(None) };
}

fn reload_crew(api: crate::api::Api, tx: async_channel::Sender<AppEvent>) {
    runtime().spawn(async move {
        if let Ok(v) = api.get("/api/crew").await {
            let _ = tx.send(AppEvent::CrewLoaded(v)).await;
        }
    });
}

impl Root {
    pub(super) fn server_key(&self, key: &str) -> Option<String> {
        self.chats
            .get(key)
            .and_then(|c| c.server_id.clone())
            .or_else(|| (!key.starts_with("tmp_")).then(|| key.to_string()))
    }

    /// The composer's choices, sent with a group message like with any other.
    fn group_options(&self) -> Value {
        json!({
            "model": self.model,
            "effort": self.prefs.effort,
            "plan_mode": self.prefs.plan_mode,
            "auto_approve_destructive": self.prefs.auto_approve_destructive,
            "web_search_enabled": self.prefs.web_search,
        })
    }

    /// Group chat send: saved at once, answered in turn; poll until the replies land.
    pub(crate) fn group_send(&mut self, key: &str, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sid) = self.server_key(key) else { return };
        if !self.attachments.is_empty() {
            self.toast("Files can't be shared in a group chat yet.");
            cx.notify();
            return;
        }
        self.composer.update(cx, |state, cx| state.set_value("", window, cx));
        self.slash_close_state();
        if let Some(chat) = self.chats.get_mut(key) {
            chat.push_user_message(&text);
            chat.error = None;
        }
        self.stream_follow = true;
        self.scroll.scroll_to_bottom();
        let (api, tx) = (self.api.clone(), self.tx.clone());
        // A chat shared with other people goes through its room.
        let (path, body) = if self.chats.get(key).is_some_and(super::crew_extras::is_shared) {
            (format!("/api/rooms/{sid}/send"), json!({ "text": text }))
        } else {
            let mut body = self.group_options();
            body["message"] = json!(text);
            (format!("/api/chats/{sid}/group/send"), body)
        };
        with(State::send_started);
        runtime().spawn(async move {
            let err = match api.post(&path, body).await {
                Ok(v) => answer_error(&v),
                Err(e) => Some(api_error_text(&e)),
            };
            with(State::send_done);
            if let Ok(v) = api.list_chats().await {
                let list = v.get("chats").and_then(Value::as_array).cloned().unwrap_or_default();
                let _ = tx.send(AppEvent::ChatsList(list)).await;
            }
            if let Some(e) = err {
                let _ = tx.send(AppEvent::Toast(e)).await;
                let _ = tx.send(AppEvent::ComposerRestore { key: sid, text }).await;
            }
        });
        self.group_watch(key.to_string(), cx);
        cx.notify();
    }

    /// Regenerate in a group: the message is already in the chat, so it is answered again, not added again.
    pub(crate) fn group_answer(&mut self, key: &str, row_id: String, cx: &mut Context<Self>) {
        let Some(sid) = self.server_key(key) else { return };
        let (api, tx) = (self.api.clone(), self.tx.clone());
        let mut body = self.group_options();
        body["message"] = json!("");
        body["answer_row"] = json!(row_id);
        with(State::send_started);
        runtime().spawn(async move {
            let r = api.post(&format!("/api/chats/{sid}/group/send"), body).await;
            with(State::send_done);
            if !matches!(&r, Ok(v) if answer_error(v).is_none()) {
                let _ = tx.send(AppEvent::Toast("Couldn't ask for another answer. Try again.".into())).await;
            }
        });
        self.group_watch(key.to_string(), cx);
        cx.notify();
    }

    /// Keep a group chat fresh while its members reply. Stops when the chat is left or quiet.
    pub(crate) fn group_watch(&mut self, key: String, cx: &mut Context<Self>) {
        if self.group_poll.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let Some(sid) = self.server_key(&key) else { return };
        with(State::drop_stale);
        let watched = key.clone();
        let task = cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                tick += 1;
                let alive = this.update(cx, |root, cx| root.group_tick(&watched, &sid, tick, cx)).unwrap_or(false);
                if !alive {
                    break;
                }
            }
        });
        self.group_poll = Some((key, task));
    }

    fn group_tick(&mut self, key: &str, sid: &str, tick: u32, cx: &mut Context<Self>) -> bool {
        let here = self.view == View::Chat && self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)).as_deref() == Some(key);
        if !here {
            self.group_poll = None;
            super::group::forget_live(key);
            return false;
        }
        if let Some(v) = with(|s| s.polled.take().filter(|(k, _)| k == key).map(|(_, v)| v)) {
            // The chat is gone (deleted elsewhere): keep what's on screen.
            if answer_error(&v).is_some() {
                self.group_poll = None;
                return false;
            }
            super::group::note_live(key, &v);
            let busy = group_busy(&v);
            let before = self.chats.get(key).map_or(0, |c| c.messages.len());
            let mut ui = crate::model::UiChat::from_json(&v);
            let shared = super::crew_extras::is_shared(&ui);
            // Stopping a reply can still add its last words.
            let last = |c: &crate::model::UiChat| (c.messages.len(), c.messages.last().map(|m| (m.id.clone(), m.text.len())));
            if shared && !busy && self.chats.get(key).map(last) == Some(last(&ui)) {
                cx.notify(); // who is replying may have changed
                return true; // nothing new; keep looking while the chat is open
            }
            ui.last_send = self.chats.get(key).and_then(|c| c.last_send.clone());
            if ui.messages.len() > before {
                // Up in the sidebar, and maybe someone joined or left.
                self.spawn_refresh_chats();
                if shared {
                    self.group_people_reload(cx);
                }
                if self.stream_follow {
                    self.scroll.scroll_to_bottom();
                }
            }
            self.chats.insert(key.to_string(), ui);
            self.allow_file_changes(key);
            cx.notify();
            if !busy && !shared {
                self.group_poll = None;
                return false;
            }
        }
        if let Some(round) = tick.is_multiple_of(POLL_TICKS).then(|| with(State::ask)).flatten() {
            let (api, key, sid) = (self.api.clone(), key.to_string(), sid.to_string());
            runtime().spawn(async move {
                let mut chat = api.get_chat(&sid).await.ok();
                // A member's reply isn't streamed, so a step waiting for an OK is asked for here.
                if let Some(chat) = chat.as_mut() {
                    if let Ok(g) = api.get(&format!("/api/chats/{sid}/gates")).await {
                        chat["gates"] = g.get("gates").cloned().unwrap_or_default();
                    }
                }
                with(|s| s.answered(round, key, chat));
            });
        }
        true
    }

    /// The name above a member's reply in a group chat, when it starts a new run.
    pub(crate) fn group_reply_label(&self, chat: &crate::model::UiChat, idx: usize) -> Option<AnyElement> {
        if chat.crew_ids.is_empty() {
            return None;
        }
        // Messages from other people carry their own name (see `render_room_message`).
        let msg = chat.messages.get(idx).filter(|m| first_of_run(chat, idx) && !super::crew_extras::is_theirs(m))?;
        let name = member_name(&self.crew_members, msg.speaker.as_deref()?).unwrap_or_else(|| "Former member".into());
        let p = self.palette;
        Some(div().pl(px(40.)).mb(px(4.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.ink_muted).child(name).into_any_element())
    }

    fn group_members_call(&mut self, key: String, add: Option<String>, remove: Option<String>, cx: &mut Context<Self>) {
        let Some(sid) = self.server_key(&key) else { return };
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let r = match (add, remove) {
                (Some(id), _) => api.post(&format!("/api/chats/{sid}/members"), json!({ "crew_id": id })).await,
                (_, Some(id)) => api.delete(&format!("/api/chats/{sid}/members/{id}")).await,
                _ => return,
            };
            match r {
                Ok(v) => match answer_error(&v) {
                    Some(e) => {
                        let _ = tx.send(AppEvent::Toast(e)).await;
                    }
                    None => {
                        let _ = tx.send(AppEvent::ChatLoaded { key, chat: v }).await;
                    }
                },
                Err(e) => {
                    let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                }
            }
        });
        cx.notify();
    }

    pub(crate) fn group_menu_open(&self) -> bool {
        ui_expanded(MENU_KEY)
    }

    pub(crate) fn group_menu_close(&self) {
        ui_set_expanded(MENU_KEY, false);
    }

    /// Who wrote a reply in a group chat: shown instead of the zWork logo.
    /// None in a normal chat. Later replies of a run keep the space empty, as the name is.
    pub(crate) fn group_reply_avatar(&self, chat: &crate::model::UiChat, idx: usize) -> Option<AnyElement> {
        let msg = chat.messages.get(idx)?;
        let id = msg.speaker.as_deref().filter(|_| !chat.crew_ids.is_empty())?;
        if !first_of_run(chat, idx) {
            return Some(div().flex_none().size(px(28.)).into_any_element());
        }
        let member = self.crew_members.iter().find(|m| s(m, "id") == id);
        Some(member.map_or_else(|| widgets::person_avatar("?", 28., &self.palette), |m| super::crew_extras::face(m, 28.)))
    }

    /// The group's faces before its name in the header, overlapping; a click opens the same menu
    /// as Invite (who's here, the invite link, adding and taking out crew).
    pub(crate) fn render_group_faces(&self, chat: &crate::model::UiChat, cx: &mut Context<Self>) -> AnyElement {
        let chat_id = chat.server_id.clone().unwrap_or_default();
        let open = self.group_menu_open();
        let mut faces = div().flex().items_center().pl(px(4.));
        // React: up to four, 26px, overlapping by 8px, each ringed in the page colour.
        for (i, id) in chat.crew_ids.iter().take(4).enumerate() {
            let face = self.crew_members.iter().find(|m| s(m, "id") == *id).map_or_else(|| widgets::person_avatar("?", 22., &self.palette), |m| super::crew_extras::face(m, 22.));
            faces = faces.child(div().when(i > 0, |d| d.ml(px(-8.))).rounded_full().border_2().border_color(self.palette.paper).bg(self.palette.paper).child(face));
        }
        div()
            .id("group_faces_btn")
            .flex()
            .flex_none()
            .items_center()
            .h(px(26.))
            .pr(px(4.))
            .mr(px(2.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(self.palette.overlay_hover))
            .occlude()
            .when(!open, |d| {
                d.on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    ui_set_expanded(MENU_KEY, true);
                    this.group_people_open(&chat_id, cx);
                    cx.notify();
                }))
            })
            .child(faces)
            .into_any_element()
    }

    /// The header's "Invite" button beside the group's name and, when open, the menu to invite
    /// people and add or take out crew.
    pub(crate) fn render_group_members(&self, chat_key: &str, chat: &crate::model::UiChat, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let open = self.group_menu_open();
        let chat_id = chat.server_id.clone().unwrap_or_default();
        let trigger = div()
            .id("group_members_btn")
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(22.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .when(open, |d| d.bg(p.overlay_selected))
            .hover(move |s| s.bg(p.overlay_hover))
            .cursor_pointer()
            .occlude()
            // While open, the menu's own click-away closes it (this button included).
            .when(!open, |d| {
                d.on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    ui_set_expanded(MENU_KEY, true);
                    this.group_people_open(&chat_id, cx);
                    cx.notify();
                }))
            })
            .child(widgets::icon(IconName::UserPlus, p.ink, 12.))
            .child("Invite");
        let mut wrap = div().relative().flex().flex_none().child(trigger);
        if !open {
            return wrap.into_any_element();
        }
        let mut list = div().flex().flex_col().gap(px(2.)).child(self.render_people(chat_key, chat, cx));
        list = list.child(div().mt(px(12.)).child(widgets::section_label("Your crew", &p)));
        if chat.crew_ids.is_empty() {
            list = list.child(div().text_size(px(12.)).text_color(p.ink_soft).child("No crew in this group. Add one to have them answer here."));
        }
        for (i, id) in chat.crew_ids.iter().enumerate() {
            let name = member_name(&self.crew_members, id).unwrap_or_else(|| "Former member".into());
            let (key, rid) = (chat_key.to_string(), id.clone());
            let remove = ask_button(format!("group_rm_{i}"), "Remove", Confirm {
                title: format!("Remove {} from this group?", quoted(&name)).into(),
                body: "They stop answering here. They stay in your crew, and you can add them again.".into(),
                keep: "Keep in group".into(),
                confirm: "Remove from group".into(),
                action: act(move |this, _, cx| this.group_members_call(key.clone(), None, Some(rid.clone()), cx)),
            }, &p, cx);
            list = list.child(member_row(&p, self.crew_members.iter().find(|m| s(m, "id") == *id), &name, remove));
        }
        let can_add = addable(&self.crew_members, &chat.crew_ids);
        if !can_add.is_empty() {
            list = list.child(div().mt(px(8.)).child(widgets::section_label("Add", &p)));
            for (i, m) in can_add.into_iter().enumerate() {
                let (key, aid) = (chat_key.to_string(), s(m, "id"));
                let add = widgets::button(format!("group_add_{i}"), "Add", BtnKind::Ghost, &p, false, cx, move |this, _w, cx| {
                    this.group_members_call(key.clone(), Some(aid.clone()), None, cx)
                });
                list = list.child(member_row(&p, Some(m), &s(m, "name"), add));
            }
        } else if chat.crew_ids.len() >= GROUP_MAX {
            list = list.child(
                div().mt(px(6.)).text_size(px(12.)).text_color(p.ink_muted).child(format!("A group chat holds up to {GROUP_MAX} members.")),
            );
        }
        list = list.child(div().mt(px(8.)).child(widgets::button("group_manage", "Manage crew", BtnKind::Ghost, &p, false, cx, |this, window, cx| {
            ui_set_expanded(MENU_KEY, false);
            this.open_view(View::Crew, window, cx);
        })));
        list = list.children(self.render_leave(chat_key, chat, cx).map(|l| div().mt(px(8.)).pt(px(10.)).border_t_1().border_color(p.line).child(l)));
        let panel = div()
            .id("group_members_menu")
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                // Answering a question asked from here leaves it open, to show how that went.
                if this.confirm.is_none() {
                    this.group_menu_close();
                    cx.notify();
                }
            }))
            // Fits right of the sidebar in the narrowest window.
            .w(px(290.))
            .max_h(px(super::mention::menu_room(640.)))
            .overflow_y_scroll()
            .p(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .child(list);
        wrap = wrap.child(div().absolute().top(relative(1.0)).mt(px(6.)).left(px(0.)).child(fade_in(div().child(panel), "group_members_in", 180, 2.)));
        wrap.into_any_element()
    }

    // -----------------------------------------------------------------------
    // Crew page
    // -----------------------------------------------------------------------

    pub(crate) fn crew_open(&mut self, cx: &mut Context<Self>) {
        with(|s| {
            s.error = None;
            s.picking = None;
            s.editing = None;
        });
        self.crew_extras_open(cx);
        reload_crew(self.api.clone(), self.tx.clone());
    }

    /// `draft` fills in a new member (a ready-made one, or a file).
    pub(super) fn crew_edit(&mut self, id: Option<String>, draft: Option<super::crew_extras::Draft>, window: &mut Window, cx: &mut Context<Self>) {
        let member = id.as_ref().and_then(|id| self.crew_members.iter().find(|m| s(m, "id") == *id).cloned());
        let (name, instr) = EDITORS.with(|e| {
            e.borrow_mut()
                .get_or_insert_with(|| {
                    use gpui_kit::component::input::InputEvent;
                    let n = cx.new(|cx| InputState::new(window, cx).placeholder("Name them"));
                    let t = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .placeholder("Find reliable sources on the topic I give you,\ncompare what they say, and give me a short\nsummary with links.")
                            .auto_grow(7, 14)
                    });
                    // Next and Save turn on as the name and job are typed; Enter in the name goes on to the job.
                    let job = t.clone();
                    cx.subscribe_in(&n, window, move |_this, n, ev: &InputEvent, window, cx| {
                        if matches!(ev, InputEvent::PressEnter { .. }) && with(|s| s.step == 0) && !n.read(cx).value().trim().is_empty() {
                            set_step(1);
                            job.update(cx, |st, cx| st.focus(window, cx));
                        }
                        cx.notify();
                    })
                    .detach();
                    cx.subscribe_in(&t, window, |_this, _t, _ev: &InputEvent, _w, cx| cx.notify()).detach();
                    (n, t)
                })
                .clone()
        });
        let start = member.as_ref().map(super::crew_extras::draft_of).or(draft).unwrap_or_default();
        super::crew_extras::edit(id.is_none(), &start);
        let new = id.is_none();
        name.update(cx, |st, cx| {
            st.set_value(start.name, window, cx);
            if new {
                st.focus(window, cx);
            }
        });
        instr.update(cx, |st, cx| st.set_value(start.instructions, window, cx));
        with(|s| {
            s.editing = Some(id);
            s.picking = None;
            s.error = None;
            s.saving = false;
            s.step = 0;
            s.arrived = false;
            s.opened += 1;
        });
        cx.notify();
    }

    /// Left and Right change the look on the first step, unless a text field has the keys.
    pub(crate) fn crew_stage_key(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        let delta = match key {
            "left" => -1,
            "right" => 1,
            _ => return false,
        };
        let open = self.view == View::Crew && with(|s| s.editing.is_some() && s.step == 0 && !s.arrived);
        if !open || window.context_stack().iter().any(|c| c.contains("Input")) {
            return false;
        }
        super::crew_extras::cycle_look(delta);
        cx.notify();
        true
    }

    /// Escape closes the editor, unless it is saving.
    pub(crate) fn crew_stage_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.view != View::Crew || with(|s| s.editing.is_none() || s.saving || s.arrived) {
            return false;
        }
        close_editor();
        cx.notify();
        true
    }

    pub(super) fn crew_save(&mut self, cx: &mut Context<Self>) {
        let Some(id) = with(|s| s.editing.clone().filter(|_| !s.saving && !s.arrived)) else { return };
        let Some((n, t)) = EDITORS.with(|e| e.borrow().clone()) else { return };
        let name = n.read(cx).value().trim().to_string();
        let instructions = t.read(cx).value().trim().to_string();
        if name.is_empty() {
            with(|s| s.error = Some("Give them a name.".into()));
            cx.notify();
            return;
        }
        let body = match super::crew_extras::finish(json!({ "name": name, "instructions": instructions })) {
            Ok(b) => b,
            Err(e) => {
                with(|s| s.error = Some(e));
                cx.notify();
                return;
            }
        };
        with(|s| {
            s.saving = true;
            s.error = None;
        });
        let (api, tx) = (self.api.clone(), self.tx.clone());
        let (new, opened) = (id.is_none(), with(|s| s.opened));
        let (done_tx, done_rx) = async_channel::bounded::<bool>(1);
        runtime().spawn(async move {
            let r = match &id {
                Some(id) => api.patch(&format!("/api/crew/{id}"), body).await,
                None => api.post("/api/crew", body).await,
            };
            let err = match r {
                Ok(v) => answer_error(&v),
                Err(e) => Some(api_error_text(&e)),
            };
            // Only the opening that saved hears the answer: one closed and reopened meanwhile stays as it is.
            let ok = err.is_none() && with(|s| s.opened == opened);
            with(|s| {
                if s.opened != opened {
                    return;
                }
                s.saving = false;
                match err {
                    Some(e) => s.error = Some(e),
                    // A new member arrives on the stage first; an edit closes at once.
                    None if new => s.arrived = true,
                    None => s.editing = None,
                }
            });
            let _ = done_tx.send(ok).await;
            reload_crew(api, tx);
        });
        cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let Ok(ok) = done_rx.recv().await else { return };
            let _ = this.update(cx, |_, cx| cx.notify());
            if ok && new {
                cx.background_executor().timer(Duration::from_millis(1700)).await;
                if with(|s| s.opened == opened && s.arrived) {
                    close_editor();
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        cx.notify();
    }

    fn crew_delete(&mut self, id: String, cx: &mut Context<Self>) {
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            if let Err(e) = api.delete(&format!("/api/crew/{id}")).await {
                let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
            }
            reload_crew(api, tx);
        });
        cx.notify();
    }

    fn crew_start_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picked) = with(|s| s.picking.clone()).filter(|p| !p.is_empty()) else { return };
        with(|s| {
            s.starting = true;
            s.error = None;
        });
        let api = self.api.clone();
        let (done_tx, done_rx) = async_channel::bounded::<Value>(1);
        runtime().spawn(async move {
            let r = api.post("/api/chats", json!({ "crew_ids": picked })).await;
            let chat = match r {
                Ok(v) => match answer_error(&v) {
                    Some(e) => Err(e),
                    None if s(&v, "id").is_empty() => Err("Couldn't start the group chat. Try again.".into()),
                    None => Ok(v),
                },
                Err(e) => Err(api_error_text(&e)),
            };
            with(|s| {
                s.starting = false;
                if let Err(e) = &chat {
                    s.error = Some(e.clone());
                }
            });
            if let Ok(v) = chat {
                let _ = done_tx.send(v).await;
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let started = done_rx.recv().await;
            let _ = this.update_in(cx, |root, window, cx| {
                if let Ok(v) = started {
                    with(|s| s.picking = None);
                    let id = s(&v, "id");
                    root.chats.insert(id.clone(), crate::model::UiChat::from_json(&v));
                    root.spawn_refresh_chats();
                    root.open_chat(&id, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_crew(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (error, picking, starting) = with(|s| (s.error.clone(), s.picking.clone(), s.starting));
        let crew = &self.crew_members;
        // The member editor is a stage over the whole window (`crew_stage`), so the page stays as it is under it.
        let busy_form = picking.is_some() || super::crew_extras::joining();
        let actions = (!busy_form).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(self.crew_extra_buttons(cx))
                .when(!crew.is_empty(), |d| {
                    d.child(vbtn("crew_group", Some(IconName::Users), "New group chat", VBtn::Secondary, false, &p, cx, |_this, _w, cx| {
                        with(|s| {
                            s.picking = Some(Vec::new());
                            s.error = None;
                        });
                        cx.notify();
                    }))
                })
                .child(vbtn("crew_new", Some(IconName::Plus), "New member", VBtn::Primary, false, &p, cx, |this, window, cx| {
                    this.crew_edit(None, None, window, cx)
                }))
                .into_any_element()
        });

        let mut col = div().flex().flex_col().gap(px(16.)).w_full().children(self.render_crew_error()).children(self.render_join(cx));
        if let Some(picked) = &picking {
            let mut rows = div().flex().flex_col().gap(px(2.));
            for (i, m) in crew.iter().enumerate() {
                let id = s(m, "id");
                let on = picked.contains(&id);
                let full = !on && picked.len() >= GROUP_MAX;
                let row = div()
                    .id(SharedString::from(format!("crew_pick_{i}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .when(on, |d| d.bg(p.overlay_selected))
                    .when(!full, |d| d.cursor_pointer().hover(move |s| s.bg(p.overlay_hover)))
                    .when(full, |d| d.opacity(0.5))
                    .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                        with(|s| {
                            if let Some(p) = s.picking.as_mut() {
                                toggle_pick(p, &id);
                            }
                        });
                        cx.notify();
                    }))
                    .child(super::crew_extras::face(m, 28.))
                    .child(div().flex_1().min_w(px(0.)).text_size(px(13.5)).text_color(p.ink).child(s(m, "name")))
                    .when(on, |d| d.child(widgets::icon(IconName::Check, p.ink, 14.)));
                rows = rows.child(row);
            }
            let dialog = widgets::card(&p)
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(section_heading(
                    &p,
                    "New group chat",
                    None,
                    Some(&format!("Choose up to {GROUP_MAX} crew. Each message is answered by the one you @name, or whoever fits best.")),
                ))
                .child(rows)
                .when_some(error.clone(), |d, e| d.child(div().text_size(px(12.5)).text_color(p.error).child(e)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().text_size(px(12.)).text_color(p.ink_muted).child(format!("{} of {GROUP_MAX} chosen", picked.len())))
                        .child(widgets::button("crew_group_cancel", "Cancel", BtnKind::Ghost, &p, false, cx, |_this, _w, cx| {
                            with(|s| s.picking = None);
                            cx.notify();
                        }))
                        .child(widgets::button(
                            "crew_group_start",
                            if starting { "Starting…" } else { "Start chat" },
                            BtnKind::Primary,
                            &p,
                            picked.is_empty() || starting,
                            cx,
                            |this, window, cx| this.crew_start_group(window, cx),
                        )),
                );
            col = col.child(dialog);
        }

        if crew.is_empty() {
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .py(px(40.))
                    .rounded(px(16.))
                    .border_1()
                    .border_dashed()
                    .border_color(p.line)
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child("No crew members yet"))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.ink_muted)
                            .child("Add a member with a clear job, then choose them in a chat or scheduled task."),
                    ),
            );
        } else {
            let mut cards = Vec::new();
            for m in crew.iter() {
                let (id, name) = (s(m, "id"), s(m, "name"));
                let (open_id, chat_id, edit_id, file_id, del_id, del_name) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), name.clone());
                let menu = vec![
                    page::menu_item("New chat", IconName::MessageSquarePlus, move |this, window, cx| {
                        this.new_chat(cx);
                        this.composer_select_crew(Some(chat_id.clone()), cx);
                        this.focus_composer(window, cx);
                    }),
                    page::menu_item("Edit", IconName::Pencil, move |this, window, cx| this.crew_edit(Some(edit_id.clone()), None, window, cx)),
                    page::menu_item("Save as file", IconName::Download, move |this, _, cx| this.crew_to_file(&file_id, cx)),
                    page::danger_item("Remove…", IconName::Trash, move |this, _, cx| {
                        let id = del_id.clone();
                        let question = Confirm {
                            title: format!("Remove {} from your crew?", quoted(&del_name)).into(),
                            body: "Their instructions are deleted for good. Chats you had with them stay.".into(),
                            keep: "Keep in crew".into(),
                            confirm: "Remove".into(),
                            action: act(move |this, _, cx| this.crew_delete(id.clone(), cx)),
                        };
                        this.ask(question, cx);
                    }),
                ];
                let menu = page::row_menu(format!("crew_more_{id}"), format!("More for {name}"), menu, &p, window, cx);
                let foot = match m.get("apps").and_then(Value::as_array).map_or(0, Vec::len) {
                    0 => "All connected apps".to_string(),
                    1 => "1 allowed app".to_string(),
                    n => format!("{n} allowed apps"),
                };
                let face = crate::ui::crew_face::crew_face(&s(m, "avatar"), &s(m, "color"), 48.);
                cards.push(self.crew_card(format!("crew_card_{id}"), face, &name, &s(m, "instructions"), foot, Some(menu), cx, move |this, window, cx| {
                    this.crew_edit(Some(open_id.clone()), None, window, cx)
                }));
            }
            let list = self.card_grid(cards, window);
            col = col.child(list);
        }
        if !busy_form {
            col = col.children(self.render_ready_made(window, cx));
        }

        // A form opens at the top of the page, however far down the button was.
        let scroll = if busy_form { "crew_form_scroll" } else { "crew_scroll" };
        // Four buttons don't fit beside the title of a small window.
        let (actions, toolbar) = if self.is_narrow(window) { (None, actions) } else { (actions, None) };
        self.page_shell_full(scroll, "Crew", "Named helpers for the jobs you ask zWork to do repeatedly.", actions, toolbar, col.into_any_element(), window, cx)
    }
}

fn member_row(p: &Palette, member: Option<&Value>, name: &str, action: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(3.))
        .child(member.map_or_else(|| widgets::person_avatar("?", 24., p), |m| super::crew_extras::face(m, 24.)))
        .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(p.ink).whitespace_nowrap().text_ellipsis().child(name.to_string()))
        .child(action)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn busy_while_anyone_is_replying() {
        assert!(group_busy(&json!({"group_busy": true})));
        assert!(group_busy(&json!({"replying": ["a"]})));
        assert!(group_busy(&json!({"running": true})));
        assert!(!group_busy(&json!({"group_busy": false, "replying": []})));
        assert!(!group_busy(&json!({})));
    }

    #[test]
    fn a_refresh_from_before_a_send_is_dropped() {
        let quiet = || Some(json!({"group_busy": false}));
        let mut st = State::default();
        let old = st.ask().expect("idle, so it asks");
        assert_eq!(st.ask(), None);
        st.send_started();
        assert_eq!(st.ask(), None);
        st.answered(old, "c".into(), quiet());
        assert!(st.polled.is_none());
        st.send_done();
        let new = st.ask().expect("saved, so it asks again");
        st.answered(old, "c".into(), quiet());
        assert!(st.polled.is_none() && st.asking);
        st.answered(new, "c".into(), quiet());
        assert!(st.polled.is_some() && !st.asking);
    }

    #[test]
    fn reads_route_errors() {
        assert_eq!(answer_error(&json!({"error": "This isn't a group chat."})).as_deref(), Some("This isn't a group chat."));
        assert_eq!(answer_error(&json!({"error": " "})), None);
        assert_eq!(answer_error(&json!({"message": {}})), None);
    }

    #[test]
    fn only_crew_outside_a_group_with_room_can_join() {
        let crew = vec![json!({"id": "a", "name": "Ana"}), json!({"id": "b", "name": "Ben"}), json!({"id": "c", "name": "Cy"})];
        let ids: Vec<&str> = addable(&crew, &["a".into()]).iter().map(|m| m["id"].as_str().unwrap_or("")).collect();
        assert_eq!(ids, ["b", "c"]);
        let full: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        assert!(addable(&crew, &full).is_empty());
        assert_eq!(member_name(&crew, "b").as_deref(), Some("Ben"));
        assert_eq!(member_name(&crew, "z"), None);
    }

    #[test]
    fn picks_at_most_four() {
        let mut picked = Vec::new();
        for id in ["a", "b", "c", "d", "e"] {
            toggle_pick(&mut picked, id);
        }
        assert_eq!(picked, ["a", "b", "c", "d"]);
        toggle_pick(&mut picked, "b");
        assert_eq!(picked, ["a", "c", "d"]);
    }

    #[test]
    fn reads_member_colours() {
        assert_eq!(hex_color("#d97757"), Some(rgb(0xd97757)));
        assert_eq!(hex_color(""), None);
        assert_eq!(hex_color("#fff"), None);
        assert_eq!(hex_color("#zzzzzz"), None);
    }

    #[test]
    fn names_the_first_reply_of_each_run() {
        assert!(starts_run(None, Some("a")));
        assert!(!starts_run(Some("a"), Some("a")));
        assert!(starts_run(Some("a"), Some("b")));
        assert!(!starts_run(Some("a"), None));
        assert_eq!(initials("ana maria lopez"), "AL");
        assert_eq!(initials("Chief of Staff"), "CS");
        assert_eq!(initials("Ada (Lee's crew)"), "A");
    }
}
