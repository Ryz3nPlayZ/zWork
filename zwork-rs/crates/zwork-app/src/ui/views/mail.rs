//! Mail: the read-only copy of the user's Gmail kept on this computer, a
//! reply box for threads that wait on an answer, and the Today extras that
//! depend on mail. Mirrors the React `MailPage` and `DraftReply`.
//!
//! State lives here, like the Meetings page: the page polls while it is open
//! and stops otherwise.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use gpui_kit::component::input::TextareaState;

use super::*;
use crate::ui::page::{act, ask_button, Confirm};
use crate::app::SettingsTab;

/// Mail is hidden in the shipped app for now (React #465, and the backend's
/// `mail::ENABLED`). Turning this on shows the Mail page and the mail parts of
/// Home; the backend switch has to be on too, or Gmail never reads connected.
pub(crate) const MAIL_VISIBLE: bool = false;

/// Messages per page of the list.
const PAGE: usize = 50;

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Folder {
    Inbox,
    Unread,
    Sent,
    All,
}

impl Folder {
    fn key(self) -> &'static str {
        match self {
            Folder::Inbox => "inbox",
            Folder::Unread => "unread",
            Folder::Sent => "sent",
            Folder::All => "all",
        }
    }
}

/// The list request for a folder and search, one page older than `before_ms`.
pub(crate) fn list_path(folder: Folder, q: &str, before_ms: Option<i64>) -> String {
    let mut path = format!("/api/mail/messages?folder={}&limit={PAGE}", folder.key());
    if !q.is_empty() {
        path.push_str(&format!("&q={}", crate::api::urlencode(q)));
    }
    if let Some(b) = before_ms {
        path.push_str(&format!("&before_ms={b}"));
    }
    path
}

/// How many half-second ticks between status checks: every 2 s while Google
/// sign-in runs, every 3 s during the first sync, otherwise every 30 s.
pub(crate) fn poll_ticks(status: Option<&Value>, connecting: bool) -> u32 {
    if connecting {
        return 4;
    }
    let first_sync = status.is_some_and(|s| {
        s.get("connected").and_then(Value::as_bool) == Some(true)
            && s.pointer("/sync/last_sync_at").is_none_or(Value::is_null)
    });
    if first_sync {
        6
    } else {
        60
    }
}

/// The address to answer in a thread: the newest message not sent by `me`.
/// Empty when the thread is only the user's own mail.
pub(crate) fn reply_to(messages: &[Value], me: &str) -> String {
    messages
        .iter()
        .rev()
        .map(|m| crate::model::s(m, "from_addr"))
        .find(|a| !a.is_empty() && (me.is_empty() || !a.eq_ignore_ascii_case(me)))
        .unwrap_or_default()
}

/// "3:05 PM" today, "Tue" this week, "Mar 4" before that.
pub(crate) fn short_date(ms: i64, now: chrono::DateTime<chrono::Local>) -> String {
    let Some(d) = chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local)) else {
        return String::new();
    };
    if d.date_naive() == now.date_naive() {
        d.format("%-I:%M %p").to_string()
    } else if now.timestamp_millis() - ms < 6 * 86_400_000 {
        d.format("%a").to_string()
    } else {
        d.format("%b %-d").to_string()
    }
}

/// " · syncing…" or " · synced 5m ago" after the account line.
pub(crate) fn sync_label(status: &Value) -> String {
    if status.pointer("/sync/running").and_then(Value::as_bool) == Some(true) {
        return " · syncing…".into();
    }
    match status.pointer("/sync/last_sync_at").and_then(Value::as_i64) {
        Some(t) => match rel_time(t).as_str() {
            "now" => " · synced just now".into(),
            ago => format!(" · synced {ago} ago"),
        },
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum DraftBusy {
    Drafting,
    Sending,
}

#[derive(Default)]
struct DraftUi {
    busy: Option<DraftBusy>,
    error: Option<String>,
    sent_to: Option<String>,
}

struct State {
    status: Option<Value>,
    status_failed: bool,
    folder: Folder,
    /// The list request (without paging) the list belongs to.
    list_key: String,
    /// The search the list belongs to (background tasks can't read the box).
    query: String,
    list: Option<Vec<Value>>,
    has_more: bool,
    loading_more: bool,
    last_sync_at: Option<i64>,
    connecting: bool,
    error: Option<String>,
    open: Option<String>,
    thread: Option<Value>,
    expanded: HashSet<String>,
    drafts: HashMap<String, DraftUi>,
    /// Today: the meeting a brief is being prepared for.
    prep_busy: Option<String>,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        status: None,
        status_failed: false,
        folder: Folder::Inbox,
        list_key: String::new(),
        query: String::new(),
        list: None,
        has_more: false,
        loading_more: false,
        last_sync_at: None,
        connecting: false,
        error: None,
        open: None,
        thread: None,
        expanded: HashSet::new(),
        drafts: HashMap::new(),
        prep_busy: None,
        dirty: false,
    })
});

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut g);
    g.dirty = true;
    r
}

fn read<R>(f: impl FnOnce(&State) -> R) -> R {
    f(&STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A reply editor: (draft item id, drafted text, editor).
type DraftEditor = (String, String, Entity<TextareaState>);

thread_local! {
    /// Reply editors by thread.
    static DRAFT_EDITORS: RefCell<HashMap<String, DraftEditor>> = RefCell::new(HashMap::new());
}

fn mail_query() -> String {
    VIEW_UI.with(|u| u.borrow().mail_last_query.clone())
}

fn fetch_status(api: crate::api::Api) {
    runtime().spawn(async move {
        let r = api.get("/api/mail/status").await;
        let reload = with(|s| {
            let Ok(v) = r else {
                s.status_failed = s.status.is_none();
                return false;
            };
            s.status_failed = false;
            if s.connecting {
                match v.pointer("/connect/state").and_then(Value::as_str) {
                    Some("done") => s.connecting = false,
                    Some("failed") => {
                        s.connecting = false;
                        s.error = Some(
                            v.pointer("/connect/error")
                                .and_then(Value::as_str)
                                .filter(|e| !e.trim().is_empty())
                                .unwrap_or("Google sign-in didn't finish. Try again.")
                                .to_string(),
                        );
                    }
                    _ => {}
                }
            }
            // New mail from the background sync: reread the list.
            let last = v.pointer("/sync/last_sync_at").and_then(Value::as_i64);
            let reload = last != s.last_sync_at && v.get("connected").and_then(Value::as_bool) == Some(true);
            s.last_sync_at = last;
            s.status = Some(v);
            reload
        });
        if reload {
            let (folder, q) = read(|s| (s.folder, s.query.clone()));
            fetch_list(api, folder, q, None);
        }
    });
}

fn fetch_list(api: crate::api::Api, folder: Folder, q: String, before_ms: Option<i64>) {
    let key = list_path(folder, &q, None);
    let path = list_path(folder, &q, before_ms);
    with(|s| {
        if before_ms.is_some() {
            s.loading_more = true;
        } else {
            s.list_key = key.clone();
            s.query = q.clone();
        }
    });
    runtime().spawn(async move {
        let got = api.get(&path).await.ok().and_then(|v| v.get("messages").and_then(Value::as_array).cloned());
        with(|s| {
            s.loading_more = false;
            // The folder or search changed while this was loading.
            if s.list_key != key {
                return;
            }
            let got = got.unwrap_or_default();
            s.has_more = got.len() >= PAGE;
            match (before_ms, s.list.as_mut()) {
                (Some(_), Some(list)) => list.extend(got),
                _ => s.list = Some(got),
            }
        });
    });
}

fn fetch_thread(api: crate::api::Api, id: String) {
    runtime().spawn(async move {
        let r = api.get(&format!("/api/mail/threads/{}", crate::api::urlencode(&id))).await;
        with(|s| {
            if s.open.as_deref() != Some(id.as_str()) {
                return;
            }
            let v = r.unwrap_or_else(|_| json!({ "messages": [] }));
            // The newest message starts open.
            if s.expanded.is_empty() {
                if let Some(last) = v.get("messages").and_then(Value::as_array).and_then(|m| m.last()) {
                    s.expanded.insert(crate::model::s(last, "id"));
                }
            }
            s.thread = Some(v);
        });
    });
}

/// After a reply was drafted, sent or a waiting thread dismissed: reread Home,
/// the Inbox count and the open thread.
async fn after_reply_change(api: crate::api::Api, tx: async_channel::Sender<AppEvent>) {
    if let Some(id) = read(|s| s.open.clone()) {
        fetch_thread(api.clone(), id);
    }
    let today = api.list_today().await.map_err(|e| api_error_text(&e));
    let _ = tx.send(AppEvent::TodayLoaded(today)).await;
    let inbox = api.list_inbox().await.map_err(|e| api_error_text(&e));
    let _ = tx.send(AppEvent::InboxLoaded(inbox)).await;
}

/// `{ok: false, error}` replies carry their reason; anything else is fine.
fn reply_error(r: &Result<Value, crate::api::ApiError>, fallback: &str) -> Option<String> {
    match r {
        Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(false) => Some(
            v.get("error").and_then(Value::as_str).filter(|e| !e.trim().is_empty()).unwrap_or(fallback).to_string(),
        ),
        Ok(_) => None,
        Err(_) => Some(fallback.to_string()),
    }
}

impl Root {
    /// Load the page and keep it fresh while it is open.
    pub(crate) fn mail_open(&mut self, cx: &mut Context<Self>) {
        fetch_status(self.api.clone());
        let folder = read(|s| s.folder);
        fetch_list(self.api.clone(), folder, mail_query(), None);
        if let Some(id) = read(|s| s.open.clone()) {
            fetch_thread(self.api.clone(), id);
        }
        self.mail_watch(cx);
    }

    fn mail_watch(&mut self, cx: &mut Context<Self>) {
        if self.mail_poll.is_some() {
            return;
        }
        self.mail_poll = Some(cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                tick += 1;
                let alive = this
                    .update(cx, |root, cx| {
                        if root.view != View::Mail {
                            root.mail_poll = None;
                            return false;
                        }
                        let every = read(|s| poll_ticks(s.status.as_ref(), s.connecting));
                        if tick.is_multiple_of(every) {
                            fetch_status(root.api.clone());
                        }
                        let dirty = std::mem::take(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()).dirty);
                        if dirty {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    fn mail_connect(&mut self, cx: &mut Context<Self>) {
        with(|s| {
            s.connecting = true;
            s.error = None;
        });
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = api.post("/api/mail/connect", json!({})).await;
            let url = r.as_ref().ok().and_then(|v| v.get("url").and_then(Value::as_str)).map(str::to_string);
            let err = match (&r, url) {
                (_, Some(u)) => crate::open::open_url(&u).err().map(|_| "Couldn't open your browser. Try again.".to_string()),
                (r, None) => Some(reply_error(r, "Couldn't start Google sign-in. Try again.").unwrap_or_else(|| "Couldn't start Google sign-in. Try again.".into())),
            };
            with(|s| {
                if err.is_some() {
                    s.connecting = false;
                    s.error = err;
                }
            });
        });
        cx.notify();
    }

    /// Sync now, clear the cache or disconnect, then reread everything.
    fn mail_action(&mut self, path: &'static str, fallback: &'static str, cx: &mut Context<Self>) {
        with(|s| s.error = None);
        let api = self.api.clone();
        let folder = read(|s| s.folder);
        let q = mail_query();
        runtime().spawn(async move {
            let r = api.post(path, json!({})).await;
            if let Some(e) = reply_error(&r, fallback) {
                with(|s| s.error = Some(e));
            }
            fetch_status(api.clone());
            fetch_list(api, folder, q, None);
        });
        cx.notify();
    }

    fn mail_set_folder(&mut self, folder: Folder, cx: &mut Context<Self>) {
        with(|s| s.folder = folder);
        fetch_list(self.api.clone(), folder, mail_query(), None);
        cx.notify();
    }

    fn mail_load_more(&mut self, cx: &mut Context<Self>) {
        let (folder, before) = read(|s| (s.folder, s.list.as_ref().and_then(|l| l.last()).and_then(|m| m.get("date_ms").and_then(Value::as_i64))));
        if let Some(b) = before {
            fetch_list(self.api.clone(), folder, mail_query(), Some(b));
        }
        cx.notify();
    }

    fn mail_show(&mut self, thread_id: String, cx: &mut Context<Self>) {
        with(|s| {
            s.open = Some(thread_id.clone());
            s.thread = None;
            s.expanded.clear();
        });
        fetch_thread(self.api.clone(), thread_id);
        cx.notify();
    }

    fn mail_back(&mut self, cx: &mut Context<Self>) {
        with(|s| {
            s.open = None;
            s.thread = None;
        });
        let folder = read(|s| s.folder);
        fetch_list(self.api.clone(), folder, mail_query(), None);
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Replies (Mail threads and Home's "Waiting on you")
    // -----------------------------------------------------------------------

    fn reply_draft(&mut self, thread_id: String, cx: &mut Context<Self>) {
        with(|s| *s.drafts.entry(thread_id.clone()).or_default() = DraftUi { busy: Some(DraftBusy::Drafting), ..Default::default() });
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let r = api.post(&format!("/api/today/waiting/{}/draft", crate::api::urlencode(&thread_id)), json!({})).await;
            let err = reply_error(&r, "Couldn't draft a reply.");
            with(|s| {
                let d = s.drafts.entry(thread_id).or_default();
                d.busy = None;
                d.error = err;
            });
            after_reply_change(api, tx).await;
        });
        cx.notify();
    }

    /// Save the edited text (when it changed), then approve the inbox item,
    /// which sends the reply. Nothing goes out without this click.
    fn reply_send(&mut self, thread_id: String, item_id: String, drafted: String, to: String, cx: &mut Context<Self>) {
        let text = DRAFT_EDITORS
            .with(|e| e.borrow().get(&thread_id).map(|(_, _, ed)| ed.clone()))
            .map(|ed| ed.read(cx).value().to_string())
            .unwrap_or_else(|| drafted.clone());
        with(|s| {
            let d = s.drafts.entry(thread_id.clone()).or_default();
            d.busy = Some(DraftBusy::Sending);
            d.error = None;
        });
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let mut err = None;
            if text.trim() != drafted.trim() {
                let r = api.patch(&format!("/api/today/drafts/{}", crate::api::urlencode(&item_id)), json!({ "body": text })).await;
                err = reply_error(&r, "Couldn't save your edits.");
            }
            if err.is_none() {
                let r = api.post(&format!("/api/inbox/{}/approve", crate::api::urlencode(&item_id)), json!({})).await;
                err = reply_error(&r, "That didn't go through. Try again.");
            }
            with(|s| {
                let d = s.drafts.entry(thread_id).or_default();
                d.busy = None;
                if err.is_none() {
                    d.sent_to = Some(to);
                }
                d.error = err;
            });
            after_reply_change(api, tx).await;
        });
        cx.notify();
    }

    /// The reply box under a thread: "Draft a reply", then read, edit and send.
    pub(super) fn draft_reply(
        &self,
        thread_id: &str,
        draft: Option<&Value>,
        to: &str,
        can_send: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let (busy, error, sent_to) = read(|s| {
            s.drafts.get(thread_id).map_or((None, None, None), |d| (d.busy, d.error.clone(), d.sent_to.clone()))
        });
        let tid = thread_id.to_string();
        if let Some(to) = sent_to {
            return div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(p.ink)
                .child(widgets::icon(IconName::Check, p.success, 14.))
                .child(format!("Sent to {to}"))
                .into_any_element();
        }
        let error_line = error.map(|e| div().text_size(px(12.)).text_color(p.error).child(e));
        let Some(draft) = draft.filter(|d| !d.is_null()) else {
            return div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(vbtn(
                    format!("reply_draft_{tid}"),
                    Some(IconName::PenLine),
                    if busy == Some(DraftBusy::Drafting) { "Drafting…" } else { "Draft a reply" },
                    VBtn::Secondary,
                    busy.is_some(),
                    &p,
                    cx,
                    move |this, _w, cx| this.reply_draft(tid.clone(), cx),
                ))
                .children(error_line)
                .into_any_element();
        };
        let item_id = crate::model::s(draft, "item_id");
        let body = crate::model::s(draft, "body");
        // One editor per thread, refilled when a new draft arrives.
        let editor = DRAFT_EDITORS.with(|e| {
            let mut map = e.borrow_mut();
            match map.get(&tid) {
                Some((i, b, ed)) if *i == item_id && *b == body => ed.clone(),
                _ => {
                    let ed = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 10));
                    ed.update(cx, |st, cx| st.set_value(body.clone(), window, cx));
                    cx.observe(&ed, |_this, _e, cx| cx.notify()).detach();
                    map.insert(tid.clone(), (item_id.clone(), body.clone(), ed.clone()));
                    ed
                }
            }
        });
        let text = editor.read(cx).value().to_string();
        let edited = text.trim() != body.trim();
        let label = match (busy, edited) {
            (Some(DraftBusy::Sending), _) => "Sending…",
            (_, true) => "Save and send",
            _ => "Approve and send",
        };
        let hint = if can_send {
            format!("Goes to {to} only when you press send. It also waits in your Inbox.")
        } else {
            "Sending uses your Gmail app connection. Connect Gmail in Settings, under Connectors, to send.".to_string()
        };
        let to_owned = to.to_string();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .child(
                div()
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper)
                    .px(px(4.))
                    .py(px(2.))
                    .child(widgets::textarea_box(&p, &editor, false)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(vbtn(
                        format!("reply_send_{tid}"),
                        Some(IconName::Check),
                        label,
                        VBtn::Primary,
                        busy.is_some() || !can_send || text.trim().is_empty(),
                        &p,
                        cx,
                        move |this, _w, cx| this.reply_send(tid.clone(), item_id.clone(), body.clone(), to_owned.clone(), cx),
                    ))
                    .child(div().flex_1().min_w(px(200.)).text_size(px(12.)).text_color(p.ink_muted).child(hint)),
            )
            .children(error_line)
            .into_any_element()
    }

    /// "Doesn't need me": drop a thread from Home's "Waiting on you".
    pub(super) fn waiting_dismiss(&mut self, thread_id: String, cx: &mut Context<Self>) {
        let (api, tx) = (self.api.clone(), self.tx.clone());
        // Gone at once; the reread below confirms it.
        if let Some(w) = self.today.get_mut("waiting").and_then(Value::as_array_mut) {
            w.retain(|x| crate::model::s(x, "thread_id") != thread_id);
        }
        runtime().spawn(async move {
            let r = api.post(&format!("/api/today/waiting/{}/dismiss", crate::api::urlencode(&thread_id)), json!({})).await;
            if let Some(e) = reply_error(&r, "Couldn't hide that message. Try again.") {
                let _ = tx.send(AppEvent::Toast(e)).await;
            }
            after_reply_change(api, tx).await;
        });
        cx.notify();
    }

    /// Home's switch for drafting replies to new mail that waits on the user.
    pub(super) fn today_set_auto_draft(&mut self, on: bool, cx: &mut Context<Self>) {
        self.today["auto_draft"] = json!(on);
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            if api.put("/api/today/settings", json!({ "auto_draft": on })).await.is_err() {
                let _ = tx.send(AppEvent::Toast("Couldn't save that setting. Try again.".into())).await;
                let today = api.list_today().await.map_err(|e| api_error_text(&e));
                let _ = tx.send(AppEvent::TodayLoaded(today)).await;
            }
        });
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Today: "Prep me for this"
    // -----------------------------------------------------------------------

    pub(super) fn today_prep_busy(id: &str) -> bool {
        read(|s| s.prep_busy.as_deref() == Some(id))
    }

    /// Ask for a brief before a meeting; it arrives as a note and opens in Notes.
    pub(super) fn today_prep(&mut self, meeting: &Value, cx: &mut Context<Self>) {
        let id = crate::model::s(meeting, "id");
        if read(|s| s.prep_busy.is_some()) {
            return;
        }
        with(|s| s.prep_busy = Some(id));
        let note_ref = meeting.get("note_ref").cloned().unwrap_or_else(|| {
            json!({
                "id": crate::model::s(meeting, "id"),
                "title": crate::model::s(meeting, "title"),
                "start": crate::model::s(meeting, "start"),
                "attendees": meeting.get("attendees").cloned().unwrap_or_else(|| json!([])),
            })
        });
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let r = api.post("/api/today/prep", json!({ "meeting": note_ref })).await;
            let out = match (&r, reply_error(&r, "Couldn't prepare a brief.")) {
                (_, Some(e)) => Err(e),
                (Ok(v), None) => v.get("note").filter(|n| !n.is_null()).cloned().ok_or_else(|| "Couldn't prepare a brief.".to_string()),
                (Err(_), None) => Err("Couldn't prepare a brief.".to_string()),
            };
            let _ = tx.send(AppEvent::PrepDone(out)).await;
        });
        cx.notify();
    }

    pub(crate) fn today_prep_done(&mut self, r: Result<Value, String>, cx: &mut Context<Self>) {
        with(|s| s.prep_busy = None);
        match r {
            Ok(note) => {
                let id = crate::model::s(&note, "id");
                self.stop_party_stream_on_exit(View::Notes, cx);
                self.view = View::Notes;
                self.notes_loaded = false;
                self.spawn_load_view(View::Notes, cx);
                self.spawn_load_view(View::Today, cx);
                self.handle_event(AppEvent::NoteLoaded { id, result: Ok(json!({ "note": note })) }, cx);
            }
            Err(e) => self.toast(e),
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    pub(crate) fn render_mail(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (status, status_failed, connecting, error, open) =
            read(|s| (s.status.clone(), s.status_failed, s.connecting, s.error.clone(), s.open.clone()));
        let loading = || div().w_full().py(px(40.)).flex().justify_center().child(div().text_size(px(12.5)).text_color(p.ink_faint).child("Loading…"));

        let Some(st) = status else {
            let body = if status_failed {
                self.empty_state(IconName::Mail, "Mail didn't load", "Check that zWork is running, then open Mail again.", None)
            } else {
                loading().into_any_element()
            };
            return self.page_shell_full("mail_scroll", "Mail", "", None, None, body, window, cx);
        };
        let flag = |k: &str| st.get(k).and_then(Value::as_bool).unwrap_or(false);
        let days = st.get("retention_days").and_then(Value::as_u64).unwrap_or(30);

        if !flag("configured") {
            let body = self.empty_state(
                IconName::Mail,
                "Gmail can't be connected here yet",
                "This version of zWork can't sign in to Google for Mail. To have zWork read and answer your email now, connect Gmail in Settings, under Connectors.",
                None,
            );
            return self.page_shell_full("mail_scroll", "Mail", "", None, None, body, window, cx);
        }
        if !flag("connected") && !flag("sign_in") {
            let action = vbtn("mail_open_connectors", Some(IconName::Plug), "Open Connectors", VBtn::Primary, false, &p, cx, |this, window, cx| {
                this.settings_tab = SettingsTab::Connectors;
                this.open_view(View::Settings, window, cx);
                this.connectors_open(cx);
            });
            let body = self.empty_state(
                IconName::Mail,
                "Read your Gmail in zWork",
                &format!("Connect Gmail in Connectors. zWork then keeps a read-only copy of the last {days} days of your mail on this computer, so it can find things fast and answer from your mail. Replies only go out when you approve them."),
                Some(action),
            );
            return self.page_shell_full("mail_scroll", "Mail", "", None, None, body, window, cx);
        }
        if !flag("connected") {
            let action = div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(vbtn(
                    "mail_connect",
                    Some(IconName::Mail),
                    if connecting { "Waiting for Google…" } else { "Connect Gmail" },
                    VBtn::Primary,
                    connecting,
                    &p,
                    cx,
                    |this, _w, cx| this.mail_connect(cx),
                ))
                .children(error.map(|e| div().text_size(px(12.)).text_color(p.error).child(e)))
                .into_any_element();
            let body = if connecting {
                self.empty_state(IconName::Mail, "Finish signing in to Google in your browser", "Come back here once Google says you can close the tab.", Some(action))
            } else {
                self.empty_state(
                    IconName::Mail,
                    "Read your Gmail in zWork",
                    &format!("zWork keeps a read-only copy of the last {days} days of your mail on this computer, so it can find things fast and answer from your mail. Replies only go out when you approve them."),
                    Some(action),
                )
            };
            return self.page_shell_full("mail_scroll", "Mail", "", None, None, body, window, cx);
        }

        let me = crate::model::s(&st, "email");
        let count = st.get("messages").and_then(Value::as_u64).unwrap_or(0);
        let subtitle = format!("{me} · {count} messages from the last {days} days{}", sync_label(&st));
        let syncing = st.pointer("/sync/running").and_then(Value::as_bool) == Some(true);

        let mut actions = div().flex().flex_row().flex_wrap().items_center().gap(px(6.)).child(vbtn(
            "mail_sync",
            Some(IconName::RefreshCw),
            if syncing { "Syncing…" } else { "Sync now" },
            VBtn::Secondary,
            syncing,
            &p,
            cx,
            |this, _w, cx| this.mail_action("/api/mail/sync", "Couldn't start syncing. Try again.", cx),
        ));
        actions = actions.child(ask_button("mail_clear", "Clear cached mail", Confirm {
            title: "Clear the mail saved here?".into(),
            body: "The copies on this computer are deleted. Nothing changes in Gmail.".into(),
            keep: "Keep mail".into(),
            confirm: "Clear mail".into(),
            action: act(|this, _, cx| this.mail_action("/api/mail/clear", "Couldn't clear the cached mail. Try again.", cx)),
        }, &p, cx));
        // Through Connectors, Gmail is disconnected there, not here.
        let direct = crate::model::s(&st, "source") != "connection";
        if direct {
            actions = actions.child(ask_button("mail_disconnect", "Disconnect Gmail", Confirm {
                title: "Disconnect Gmail?".into(),
                body: "zWork stops reading your mail. You can connect it again any time.".into(),
                keep: "Keep connected".into(),
                confirm: "Disconnect".into(),
                action: act(|this, _, cx| this.mail_action("/api/mail/disconnect", "Couldn't disconnect Gmail. Try again.", cx)),
            }, &p, cx));
        }

        let mut col = div().flex().flex_col().gap(px(12.)).w_full();
        let banner = |text: String, tone: Rgba| {
            div()
                .w_full()
                .px(px(16.))
                .py(px(12.))
                .rounded(px(16.))
                .border_1()
                .border_color(alpha(tone, 0.30))
                .bg(alpha(tone, 0.10))
                .text_size(px(12.5))
                .line_height(px(20.))
                .text_color(p.ink)
                .child(text)
        };
        if ui_expanded("mail_clear_confirm") {
            col = col.child(banner(
                "Clear cached mail? This deletes the copy of your mail on this computer and pauses syncing. Nothing changes in Gmail. Sync now starts it again.".into(),
                p.error,
            ));
        }
        if direct && ui_expanded("mail_disconnect_confirm") {
            col = col.child(banner(
                "Disconnect Gmail? zWork signs out of Google and deletes the mail cached on this computer. Nothing changes in Gmail.".into(),
                p.error,
            ));
        }
        if let Some(e) = error {
            col = col.child(banner(e, p.error));
        }
        if flag("needs_reauth") {
            let mut b = banner("Google signed zWork out, so mail isn't syncing. Sign in again to pick up new mail.".into(), p.warning)
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.));
            if flag("sign_in") {
                b = b.child(vbtn("mail_reauth", None, if connecting { "Waiting for Google…" } else { "Sign in again" }, VBtn::Secondary, connecting, &p, cx, |this, _w, cx| {
                    this.mail_connect(cx)
                }));
            }
            col = col.child(b);
        } else if flag("paused") {
            col = col.child(banner("Syncing is paused because the cache was cleared. Sync now starts it again.".into(), p.warning));
        } else if let Some(e) = st.pointer("/sync/last_error").and_then(Value::as_str).filter(|e| !e.trim().is_empty()) {
            col = col.child(banner(format!("The last sync didn't finish: {e}"), p.warning));
        }

        if let Some(thread_id) = open {
            col = col.child(self.render_mail_thread(&thread_id, &me, window, cx));
            return self.page_shell_full("mail_scroll", "Mail", &subtitle, Some(actions.into_any_element()), None, col.into_any_element(), window, cx);
        }

        let search = cached_search_input(3, "Search mail", window, cx);
        let query = search.read(cx).value().trim().to_string();
        let searched = VIEW_UI.with(|u| {
            let mut b = u.borrow_mut();
            let changed = b.mail_last_query != query;
            b.mail_last_query = query.clone();
            changed
        });
        let (folder, list, has_more, loading_more) = read(|s| (s.folder, s.list.clone(), s.has_more, s.loading_more));
        if searched {
            fetch_list(self.api.clone(), folder, query.clone(), None);
        }
        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(segmented(
                "mail_folder",
                &[(Folder::Inbox, "Inbox", None), (Folder::Unread, "Unread", None), (Folder::Sent, "Sent", None), (Folder::All, "All mail", None)],
                &folder,
                &p,
                cx,
                |this, f, _w, cx| this.mail_set_folder(f, cx),
            ))
            .child(div().w(px(240.)).child(widgets::input_box(&p, &search)))
            .into_any_element();

        match list {
            None => col = col.child(loading()),
            Some(list) if list.is_empty() => {
                let (title, body) = if !query.is_empty() {
                    ("No mail matches that search", "")
                } else if st.pointer("/sync/last_sync_at").is_none_or(Value::is_null) {
                    ("Getting your mail", "The first sync can take a minute. New mail shows up here as it arrives.")
                } else {
                    ("Nothing here", "")
                };
                col = col.child(self.empty_state(IconName::Mail, title, body, None));
            }
            Some(list) => {
                let now = chrono::Local::now();
                let total = list.len();
                let mut card = div().flex().flex_col().w_full().rounded(px(16.)).border_1().border_color(p.line).bg(p.paper_raised).overflow_hidden();
                for (i, m) in list.iter().enumerate() {
                    card = card.child(self.mail_row(m, folder, i + 1 == total, now, cx));
                }
                col = col.child(card);
                if has_more {
                    col = col.child(div().flex().justify_center().child(vbtn(
                        "mail_more",
                        None,
                        if loading_more { "Loading…" } else { "Load more" },
                        VBtn::Secondary,
                        loading_more,
                        &p,
                        cx,
                        |this, _w, cx| this.mail_load_more(cx),
                    )));
                }
            }
        }
        self.page_shell_full("mail_scroll", "Mail", &subtitle, Some(actions.into_any_element()), Some(toolbar), col.into_any_element(), window, cx)
    }

    fn mail_row(&self, m: &Value, folder: Folder, last: bool, now: chrono::DateTime<chrono::Local>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let thread_id = crate::model::s(m, "thread_id");
        let unread = m.get("unread").and_then(Value::as_bool).unwrap_or(false);
        let who = if folder == Folder::Sent {
            let to: Vec<String> = m.get("to").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            format!("To {}", if to.is_empty() { "(no one)".to_string() } else { to.join(", ") })
        } else {
            pick_str(m, &["from_name", "from_addr"]).unwrap_or_default()
        };
        let threads = m.get("thread_count").and_then(Value::as_i64).unwrap_or(1);
        let subject = pick_str(m, &["subject"]).unwrap_or_else(|| "(no subject)".into());
        let snippet = crate::model::s(m, "snippet");
        let line = if snippet.is_empty() { subject } else { format!("{subject} · {snippet}") };
        let date = short_date(m.get("date_ms").and_then(Value::as_i64).unwrap_or(0), now);
        hover_bg(format!("mail_row_{}", crate::model::s(m, "id")), p.paper_raised, p.paper_raised.blend(p.overlay_hover), cx, move |el, cx| {
            el.flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .w_full()
                .px(px(14.))
                .py(px(10.))
                .cursor_pointer()
                .when(!last, |d| d.border_b_1().border_color(p.line_soft))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    clear_hover_state();
                    this.mail_show(thread_id.clone(), cx)
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(1.))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .min_w(px(0.))
                                        .text_size(px(13.))
                                        .font_weight(if unread { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(p.ink)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(who),
                                )
                                .when(threads > 1, |d| d.child(div().flex_none().text_size(px(12.)).text_color(p.ink_faint).child(threads.to_string()))),
                        )
                        .child(div().text_size(px(12.)).text_color(p.ink_muted).whitespace_nowrap().text_ellipsis().child(line)),
                )
                .when(unread, |d| d.child(badge(&p, "Unread", Tone::Info)))
                .child(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child(date))
        })
    }

    fn render_mail_thread(&self, thread_id: &str, me: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (thread, expanded) = read(|s| (s.thread.clone(), s.expanded.clone()));
        let messages: Vec<Value> = thread.as_ref().and_then(|t| t.get("messages").and_then(Value::as_array).cloned()).unwrap_or_default();
        let subject = messages
            .iter()
            .rev()
            .chain(messages.first())
            .map(|m| crate::model::s(m, "subject"))
            .find(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "(no subject)".into());
        let gmail = format!(
            "https://mail.google.com/mail/u/?authuser={}#all/{}",
            crate::api::urlencode(me),
            crate::api::urlencode(thread_id)
        );
        let bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(vbtn("mail_back", Some(IconName::ArrowLeft), "Back", VBtn::Ghost, false, &p, cx, |this, _w, cx| this.mail_back(cx)))
            .child(div().flex_1().min_w(px(0.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(if thread.is_some() { subject } else { String::new() }))
            .child(vbtn("mail_gmail", Some(IconName::ExternalLink), "Open in Gmail", VBtn::Secondary, false, &p, cx, move |this, _w, _cx| {
                if crate::open::open_url(&gmail).is_err() {
                    this.toast("Couldn't open your browser. Try again.");
                }
            }));
        let mut col = div().flex().flex_col().gap(px(12.)).w_full().child(bar);
        let Some(thread) = thread else {
            return col
                .child(div().w_full().py(px(40.)).flex().justify_center().child(div().text_size(px(12.5)).text_color(p.ink_faint).child("Loading…")))
                .into_any_element();
        };
        if messages.is_empty() {
            return col
                .child(self.empty_state(IconName::Mail, "This thread isn't cached any more", "It may be older than the cache keeps, or it was deleted in Gmail.", None))
                .into_any_element();
        }
        let total = messages.len();
        let mut card = div().flex().flex_col().w_full().rounded(px(16.)).border_1().border_color(p.line).bg(p.paper_raised).overflow_hidden();
        for (i, m) in messages.iter().enumerate() {
            let id = crate::model::s(m, "id");
            let open = expanded.contains(&id);
            let name = crate::model::s(m, "from_name");
            let addr = crate::model::s(m, "from_addr");
            let list = |k: &str| m.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            let sub = if open {
                let (to, cc) = (list("to"), list("cc"));
                let mut line = format!("To {}", if to.is_empty() { "(no one)" } else { to.as_str() });
                if !cc.is_empty() {
                    line.push_str(&format!(" · Cc {cc}"));
                }
                line
            } else {
                crate::model::s(m, "snippet")
            };
            let when = chrono::DateTime::from_timestamp_millis(m.get("date_ms").and_then(Value::as_i64).unwrap_or(0))
                .map(|d| d.with_timezone(&chrono::Local).format("%a %b %-d, %-I:%M %p").to_string())
                .unwrap_or_default();
            let body = Some(crate::model::s(m, "body")).filter(|b| !b.trim().is_empty()).unwrap_or_else(|| crate::model::s(m, "snippet"));
            let toggle_id = id.clone();
            let head = div()
                .id(SharedString::from(format!("mail_msg_{id}")))
                .flex()
                .flex_row()
                .items_start()
                .gap(px(12.))
                .w_full()
                .cursor_pointer()
                .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                    with(|s| {
                        if !s.expanded.remove(&toggle_id) {
                            s.expanded.insert(toggle_id.clone());
                        }
                    });
                    cx.notify();
                }))
                .child(icon_tile(&p, IconName::User, Tone::Neutral, false))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(1.))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .gap(px(6.))
                                .child(div().min_w(px(0.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).whitespace_nowrap().text_ellipsis().child(if name.is_empty() { addr.clone() } else { name.clone() }))
                                .when(!name.is_empty(), |d| d.child(div().min_w(px(0.)).text_size(px(12.)).text_color(p.ink_faint).whitespace_nowrap().text_ellipsis().child(addr.clone())))
                                .child(div().flex_1())
                                .child(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child(when)),
                        )
                        .child(div().text_size(px(12.)).text_color(p.ink_muted).whitespace_nowrap().text_ellipsis().child(sub)),
                );
            let mut row = div().flex().flex_col().w_full().px(px(16.)).py(px(12.)).when(i + 1 != total, |d| d.border_b_1().border_color(p.line_soft)).child(head);
            if open {
                row = row.child(div().mt(px(12.)).pl(px(44.)).text_size(px(13.)).line_height(px(21.)).text_color(p.ink).whitespace_normal().child(body));
            }
            card = card.child(row);
        }
        col = col.child(card);
        let to = reply_to(&messages, me);
        if !to.is_empty() {
            let can_send = thread.get("can_send").and_then(Value::as_bool).unwrap_or(false);
            col = col.child(self.draft_reply(thread_id, thread.get("draft"), &to, can_send, window, cx));
        }
        col.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{list_path, poll_ticks, reply_to, short_date, sync_label, Folder};
    use chrono::TimeZone;
    use serde_json::json;

    #[test]
    fn list_requests() {
        assert_eq!(list_path(Folder::Inbox, "", None), "/api/mail/messages?folder=inbox&limit=50");
        assert_eq!(list_path(Folder::Sent, "tax form", Some(42)), "/api/mail/messages?folder=sent&limit=50&q=tax%20form&before_ms=42");
    }

    #[test]
    fn polls_faster_while_something_moves() {
        assert_eq!(poll_ticks(None, true), 4);
        assert_eq!(poll_ticks(Some(&json!({"connected": true, "sync": {"last_sync_at": null}})), false), 6);
        assert_eq!(poll_ticks(Some(&json!({"connected": true, "sync": {"last_sync_at": 5}})), false), 60);
        assert_eq!(poll_ticks(Some(&json!({"connected": false, "sync": {}})), false), 60);
    }

    #[test]
    fn replies_go_to_the_newest_other_sender() {
        let msgs = [json!({"from_addr": "ana@x.com"}), json!({"from_addr": "Me@x.com"})];
        assert_eq!(reply_to(&msgs, "me@x.com"), "ana@x.com");
        assert_eq!(reply_to(&msgs[1..], "me@x.com"), "");
        assert_eq!(reply_to(&msgs, ""), "Me@x.com");
    }

    #[test]
    fn dates() {
        let now = chrono::Local.with_ymd_and_hms(2026, 3, 10, 15, 0, 0).unwrap();
        let at = |d, h| chrono::Local.with_ymd_and_hms(2026, 3, d, h, 5, 0).unwrap().timestamp_millis();
        assert_eq!(short_date(at(10, 9), now), "9:05 AM");
        assert_eq!(short_date(at(8, 9), now), "Sun");
        assert_eq!(short_date(at(1, 9), now), "Mar 1");
    }

    #[test]
    fn sync_line() {
        assert_eq!(sync_label(&json!({"sync": {"running": true}})), " · syncing…");
        assert_eq!(sync_label(&json!({"sync": {"running": false, "last_sync_at": null}})), "");
    }
}
