//! Meetings: record a meeting, and read or edit the notes zWork writes from it.
//! Mirrors the React `MeetingsPage` and `meetingRecorder`: the app captures the
//! microphone and streams 16 kHz PCM to `/api/meetings/{id}/audio` every few
//! seconds; the backend adds what the computer plays (where it can), turns it
//! into text on this computer and writes the notes.
//!
//! State lives here, like the Settings pages: the page polls while it is open
//! (or while a recording runs) and stops otherwise.

use std::sync::{LazyLock, Mutex};

use gpui_kit::component::input::TextareaState;

use super::*;
use crate::ui::page::{act, ask_button, quoted, Confirm};
use crate::dictation::MicTap;
use crate::ui::motion::{self, Feel};

const MB: f64 = 1_000_000.0;
/// How often captured microphone audio is sent to the backend.
const SEND_EVERY: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

/// A pending (stopped, not yet written up) recording is still moving.
pub(crate) fn pending_busy(p: &Value) -> bool {
    matches!(p.get("stage").and_then(Value::as_str), Some("downloading" | "transcribing" | "writing"))
}

/// The line under a pending recording, as the React page words it.
pub(crate) fn pending_text(p: &Value) -> String {
    match p.get("stage").and_then(Value::as_str) {
        Some("downloading") => "Waiting for the speech model to finish downloading".into(),
        Some("transcribing") => match p.get("progress").and_then(Value::as_u64).filter(|n| *n > 0) {
            Some(n) => format!("Turning speech into text, {n}%"),
            None => "Turning speech into text".into(),
        },
        Some("writing") => "Writing the notes".into(),
        Some("failed") => p
            .get("error")
            .and_then(Value::as_str)
            .filter(|e| !e.trim().is_empty())
            .unwrap_or("The notes couldn't be written.")
            .into(),
        _ => "zWork closed before the notes were written.".into(),
    }
}

/// Something on the page changes by itself: poll the status every second.
pub(crate) fn status_moving(status: &Value) -> bool {
    let downloading = status.pointer("/model/download/active").and_then(Value::as_bool).unwrap_or(false);
    let recording = status.get("recording").is_some_and(|r| !r.is_null());
    let pending = status.get("pending").and_then(Value::as_array).is_some_and(|a| a.iter().any(pending_busy));
    downloading || recording || pending
}

/// "4:07" or "1:02:09".
pub(crate) fn elapsed_label(secs: i64) -> String {
    let s = secs.max(0);
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn started_label(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&chrono::Local).format("%a %b %-d, %-I:%M %p").to_string())
        .unwrap_or_default()
}

fn meetings_query() -> String {
    VIEW_UI.with(|u| u.borrow().meetings_last_query.clone())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Rec {
    id: String,
    started_at: i64,
    system_audio: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Save {
    Idle,
    Saving,
    Failed,
}

struct State {
    /// None until the first list arrives.
    list: Option<Vec<Value>>,
    status: Option<Value>,
    rec: Option<Rec>,
    starting: bool,
    stopping: bool,
    error: Option<String>,
    open_id: Option<String>,
    open: Option<Value>,
    open_missing: bool,
    editing: bool,
    save: Save,
    last_pending: usize,
    /// This window is sending microphone audio for `rec`.
    streaming: bool,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        list: None,
        status: None,
        rec: None,
        starting: false,
        stopping: false,
        error: None,
        open_id: None,
        open: None,
        open_missing: false,
        editing: false,
        save: Save::Idle,
        last_pending: 0,
        streaming: false,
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

thread_local! {
    /// Title and body editors, made the first time someone edits a meeting.
    static EDITORS: RefCell<Option<(Entity<InputState>, Entity<TextareaState>)>> = const { RefCell::new(None) };
}

fn fetch_list(api: crate::api::Api, q: String) {
    runtime().spawn(async move {
        let path = if q.is_empty() { "/api/meetings".to_string() } else { format!("/api/meetings?q={}", crate::api::urlencode(&q)) };
        let list = api.get(&path).await.ok().and_then(|v| v.get("meetings").and_then(Value::as_array).cloned());
        with(|s| s.list = Some(list.unwrap_or_default()));
    });
}

fn fetch_status(api: crate::api::Api, q: String) {
    runtime().spawn(async move {
        let Ok(v) = api.get("/api/meetings/status").await else { return };
        let pending = v.get("pending").and_then(Value::as_array).map_or(0, Vec::len);
        let reload = with(|s| {
            // A recording that is running in the backend but not from this
            // window (zWork reopened mid-meeting): show it so it can be stopped.
            // It also lets go of one that ended elsewhere.
            if !s.starting && !s.stopping && !s.streaming {
                s.rec = v.get("recording").filter(|r| !r.is_null()).map(|r| Rec {
                    id: crate::model::s(r, "id"),
                    started_at: r.get("started_at").and_then(Value::as_i64).unwrap_or_else(now_ms),
                    system_audio: r.get("system_audio").and_then(Value::as_bool).unwrap_or(false),
                });
            }
            // A finished write-up leaves the pending list and joins the meetings.
            let reload = pending < s.last_pending;
            s.last_pending = pending;
            s.status = Some(v);
            reload
        });
        if reload {
            fetch_list(api, q);
        }
    });
}

/// Sends the microphone to the backend every few seconds until the tap stops,
/// then sends the rest and stops the recording so the notes get written.
fn stream_audio(api: crate::api::Api, id: String, tap: MicTap) {
    runtime().spawn(async move {
        let mut last = std::time::Instant::now();
        while tap.is_active() {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if last.elapsed() >= SEND_EVERY {
                last = std::time::Instant::now();
                let pcm = tap.take_pcm16();
                // A dropped piece only loses those seconds, not the meeting.
                if !pcm.is_empty() {
                    let _ = api.send_meeting_audio(&id, &pcm).await;
                }
            }
        }
        let pcm = tap.take_pcm16();
        if !pcm.is_empty() {
            let _ = api.send_meeting_audio(&id, &pcm).await;
        }
        stop_recording(api, id).await;
    });
}

async fn stop_recording(api: crate::api::Api, id: String) {
    let r = api.post(&format!("/api/meetings/{id}/stop"), json!({})).await;
    let err = match r {
        Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(false) => {
            Some(v.get("error").and_then(Value::as_str).unwrap_or("The recording couldn't be stopped.").to_string())
        }
        Ok(_) => None,
        Err(e) => Some(api_error_text(&e)),
    };
    with(|s| {
        s.rec = None;
        s.stopping = false;
        s.streaming = false;
        if err.is_some() {
            s.error = err;
        }
    });
    fetch_status(api, String::new());
}

fn delete_question(title: &str, id: String) -> Confirm {
    Confirm {
        title: format!("Delete {}?", quoted(title)).into(),
        body: "The notes and the recording are removed from this computer for good.".into(),
        keep: "Keep meeting".into(),
        confirm: "Delete meeting".into(),
        action: act(move |this, _, cx| this.meetings_delete(&id, cx)),
    }
}

impl Root {
    /// Load the page and keep it fresh while it is open or a recording runs.
    pub(crate) fn meetings_open(&mut self, cx: &mut Context<Self>) {
        fetch_list(self.api.clone(), meetings_query());
        fetch_status(self.api.clone(), meetings_query());
        self.meetings_watch(cx);
    }

    fn meetings_watch(&mut self, cx: &mut Context<Self>) {
        if self.meetings_poll.is_some() {
            return;
        }
        self.meetings_poll = Some(cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                tick += 1;
                let alive = this
                    .update(cx, |root, cx| {
                        let (rec, starting, stopping, moving) =
                            read(|s| (s.rec.is_some(), s.starting, s.stopping, s.status.as_ref().is_some_and(status_moving)));
                        // The start request failed: let go of the microphone.
                        if !rec && !starting && root.meeting_recorder.is_some() {
                            root.meeting_recorder = None;
                        }
                        let busy = rec || starting || stopping || root.meeting_recorder.is_some();
                        if root.view != View::Meetings && !busy {
                            root.meetings_poll = None;
                            // Paint the end of the recording: the sidebar pill goes.
                            cx.notify();
                            return false;
                        }
                        if moving && tick.is_multiple_of(2) {
                            fetch_status(root.api.clone(), String::new());
                        }
                        let dirty = std::mem::take(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()).dirty);
                        // The recording clock ticks on every page: the sidebar shows it too.
                        if dirty || rec {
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

    fn meetings_start(&mut self, cx: &mut Context<Self>) {
        if read(|s| s.rec.is_some() || s.starting || s.stopping) {
            return;
        }
        // Ask for the microphone first: if that's refused, nothing is left half-open.
        let recorder = match crate::dictation::Recorder::start(&self.prefs.microphone) {
            Ok(r) => r,
            Err(e) => {
                with(|s| s.error = Some(e));
                cx.notify();
                return;
            }
        };
        let tap = recorder.tap();
        self.meeting_recorder = Some(recorder);
        with(|s| {
            s.starting = true;
            s.error = None;
        });
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = api.post("/api/meetings/start", json!({})).await;
            let started = match r {
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) && v.get("id").is_some() => Ok(Rec {
                    id: crate::model::s(&v, "id"),
                    started_at: v.get("started_at").and_then(Value::as_i64).unwrap_or_else(now_ms),
                    system_audio: v.get("system_audio").and_then(Value::as_bool).unwrap_or(false),
                }),
                Ok(v) => Err(v.get("error").and_then(Value::as_str).unwrap_or("The recording couldn't start.").to_string()),
                Err(e) => Err(api_error_text(&e)),
            };
            match started {
                Ok(rec) => {
                    let id = rec.id.clone();
                    with(|s| {
                        s.rec = Some(rec);
                        s.starting = false;
                        s.streaming = true;
                    });
                    stream_audio(api, id, tap);
                }
                Err(e) => with(|s| {
                    s.starting = false;
                    s.error = Some(e);
                }),
            }
        });
        self.meetings_watch(cx);
        cx.notify();
    }

    fn meetings_stop(&mut self, cx: &mut Context<Self>) {
        let Some(rec) = read(|s| s.rec.clone()).filter(|_| !read(|s| s.stopping)) else { return };
        with(|s| s.stopping = true);
        if self.meeting_recorder.take().is_none() {
            // No microphone here (zWork reopened mid-meeting): just stop it.
            let api = self.api.clone();
            runtime().spawn(stop_recording(api, rec.id));
        }
        // Otherwise dropping the recorder ends the tap; stream_audio sends the
        // rest and stops the recording.
        cx.notify();
    }

    fn meetings_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let q = meetings_query();
        let id = id.to_string();
        with(|s| {
            if s.open_id.as_deref() == Some(id.as_str()) {
                s.open_id = None;
                s.open = None;
                s.editing = false;
            }
        });
        runtime().spawn(async move {
            if let Err(e) = api.delete(&format!("/api/meetings/{id}")).await {
                with(|s| s.error = Some(api_error_text(&e)));
            }
            fetch_list(api.clone(), q.clone());
            fetch_status(api, q);
        });
        cx.notify();
    }

    fn meetings_retry(&mut self, id: &str) {
        let api = self.api.clone();
        let id = id.to_string();
        runtime().spawn(async move {
            match api.post(&format!("/api/meetings/{id}/process"), json!({})).await {
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(false) => {
                    let e = v.get("error").and_then(Value::as_str).unwrap_or("That didn't work. Try again.").to_string();
                    with(|s| s.error = Some(e));
                }
                Err(e) => with(|s| s.error = Some(api_error_text(&e))),
                Ok(_) => {}
            }
            fetch_status(api, String::new());
        });
    }

    fn meetings_download_model(&mut self) {
        let api = self.api.clone();
        runtime().spawn(async move {
            let _ = api.post("/api/meetings/model", json!({})).await;
            fetch_status(api, String::new());
        });
    }

    fn meetings_show(&mut self, id: &str, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let id = id.to_string();
        with(|s| {
            s.open_id = Some(id.clone());
            s.open = None;
            s.open_missing = false;
            s.editing = false;
            s.save = Save::Idle;
        });
        runtime().spawn(async move {
            let r = api.get(&format!("/api/meetings/{id}")).await;
            with(|s| {
                if s.open_id.as_deref() != Some(id.as_str()) {
                    return;
                }
                match r.ok().and_then(|v| v.get("meeting").cloned()) {
                    Some(m) => s.open = Some(m),
                    None => s.open_missing = true,
                }
            });
        });
        cx.notify();
    }

    fn meetings_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = read(|s| s.open.clone()) else { return };
        let (title, body) = EDITORS.with(|e| {
            e.borrow_mut()
                .get_or_insert_with(|| {
                    let t = cx.new(|cx| InputState::new(window, cx).placeholder("Title"));
                    let b = cx.new(|cx| TextareaState::new(window, cx).placeholder("Meeting notes").auto_grow(12, 60));
                    (t, b)
                })
                .clone()
        });
        title.update(cx, |st, cx| st.set_value(crate::model::s(&m, "title"), window, cx));
        body.update(cx, |st, cx| st.set_value(crate::model::s(&m, "body"), window, cx));
        with(|s| {
            s.editing = true;
            s.save = Save::Idle;
        });
        cx.notify();
    }

    /// Saves the editors when something changed; `finish` leaves edit mode.
    fn meetings_save(&mut self, finish: bool, cx: &mut Context<Self>) {
        let Some((id, m)) = read(|s| s.open_id.clone().zip(s.open.clone())) else { return };
        let Some((t, b)) = EDITORS.with(|e| e.borrow().clone()) else { return };
        let title = t.read(cx).value().trim().to_string();
        let body = b.read(cx).value().to_string();
        // A blank title isn't saved; the meeting keeps its own.
        let title = if title.is_empty() { crate::model::s(&m, "title") } else { title };
        let changed = title != crate::model::s(&m, "title") || body != crate::model::s(&m, "body");
        with(|s| {
            if finish {
                s.editing = false;
            }
            if changed {
                s.save = Save::Saving;
                if let Some(o) = s.open.as_mut() {
                    o["title"] = json!(title);
                    o["body"] = json!(body);
                }
            }
        });
        if changed {
            let api = self.api.clone();
            let q = meetings_query();
            runtime().spawn(async move {
                let r = api.put(&format!("/api/meetings/{id}"), json!({ "title": title, "body": body })).await;
                let saved = match r {
                    Ok(v) => v.get("meeting").cloned().filter(|_| v.get("ok").and_then(Value::as_bool) != Some(false)),
                    Err(_) => None,
                };
                with(|s| match saved {
                    Some(m) => {
                        if s.open_id.as_deref() == Some(id.as_str()) {
                            s.open = Some(m);
                        }
                        s.save = Save::Idle;
                    }
                    None => {
                        // Keep the words on screen so nothing is lost; say it didn't save.
                        s.save = Save::Failed;
                        s.editing = true;
                    }
                });
                fetch_list(api, q);
            });
        }
        cx.notify();
    }

    fn meetings_back(&mut self, cx: &mut Context<Self>) {
        if read(|s| s.editing) {
            self.meetings_save(true, cx);
        }
        if read(|s| s.save) == Save::Failed {
            return;
        }
        with(|s| {
            s.open_id = None;
            s.open = None;
            s.editing = false;
        });
        fetch_list(self.api.clone(), meetings_query());
        cx.notify();
    }

    fn meetings_ask(&mut self, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = format!("About my meeting \"{title}\": ");
        self.ask_in_new_chat(&prompt, window, cx);
    }

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    pub(crate) fn render_meetings(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if read(|s| s.open_id.is_some()) {
            return self.render_meeting(window, cx);
        }
        let p = self.palette;
        let search = cached_search_input(2, "Search meetings", window, cx);
        let query = search.read(cx).value().trim().to_string();
        // A new search (typing settled for a render) asks the backend, which also
        // looks through transcripts.
        let searched = VIEW_UI.with(|u| {
            let mut b = u.borrow_mut();
            if b.meetings_last_query != query {
                b.meetings_last_query = query.clone();
                true
            } else {
                false
            }
        });
        if searched {
            fetch_list(self.api.clone(), query.clone());
        }
        let (list, status, rec, starting, stopping, error) =
            read(|s| (s.list.clone(), s.status.clone(), s.rec.clone(), s.starting, s.stopping, s.error.clone()));
        let recording = rec.is_some();

        let actions = (!recording).then(|| {
            vbtn(
                "meetings_record",
                Some(IconName::Mic),
                if starting { "Starting…" } else { "Record a meeting" },
                VBtn::Primary,
                starting || stopping,
                &p,
                cx,
                |this, _w, cx| this.meetings_start(cx),
            )
        });
        let toolbar = div().w(px(260.)).child(widgets::input_box(&p, &search)).into_any_element();

        let mut col = div().flex().flex_col().gap(px(16.)).w_full();
        if let Some(rec) = &rec {
            col = col.child(self.meetings_live_card(rec, stopping, cx));
        }
        if let Some(e) = error {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(12.))
                    .w_full()
                    .px(px(16.))
                    .py(px(12.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(alpha(p.error, 0.25))
                    .bg(alpha(p.error, 0.10))
                    .child(div().flex_1().min_w(px(0.)).text_size(px(12.5)).line_height(px(20.)).text_color(p.ink).child(e))
                    .child(vbtn("meetings_err_dismiss", None, "Dismiss", VBtn::Ghost, false, &p, cx, |_this, _w, cx| {
                        with(|s| s.error = None);
                        cx.notify();
                    })),
            );
        }

        if let Some(st) = &status {
            let ready = st.pointer("/model/ready").and_then(Value::as_bool).unwrap_or(true);
            let bytes = st.pointer("/model/bytes").and_then(Value::as_f64).unwrap_or(0.0);
            let active = st.pointer("/model/download/active").and_then(Value::as_bool).unwrap_or(false);
            let failed = st.pointer("/model/download/error").is_some_and(|e| !e.is_null());
            if !ready && failed {
                col = col.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.))
                        .w_full()
                        .px(px(16.))
                        .py(px(12.))
                        .rounded(px(16.))
                        .border_1()
                        .border_color(alpha(p.warning, 0.30))
                        .bg(alpha(p.warning, 0.10))
                        .child(div().flex_1().min_w(px(0.)).text_size(px(12.5)).line_height(px(20.)).text_color(p.ink).child(
                            "The speech model didn't finish downloading. Check the internet connection, then try again.",
                        ))
                        .child(vbtn("meetings_model_retry", Some(IconName::RotateCw), "Try again", VBtn::Secondary, false, &p, cx, |this, _w, cx| {
                            this.meetings_download_model();
                            cx.notify();
                        })),
                );
            } else if !ready && active {
                let done = st.pointer("/model/download/done").and_then(Value::as_f64).unwrap_or(0.0);
                let total = st.pointer("/model/download/total").and_then(Value::as_f64).filter(|t| *t > 0.0).unwrap_or(bytes);
                let frac = if total > 0.0 { (done / total).clamp(0.0, 1.0) as f32 } else { 0.0 };
                col = col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .w_full()
                        .px(px(16.))
                        .py(px(12.))
                        .rounded(px(16.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.paper_raised)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(12.5))
                                .child(div().text_color(p.ink).child("Downloading the speech model (once)"))
                                .child(div().text_color(p.ink_muted).child(format!("{:.0} of {:.0} MB", done / MB, total / MB))),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded_full()
                                .bg(p.line)
                                // The bar moves over 500ms (React's `transition-[width] duration-500 ease-smooth`).
                                .child(div().h_full().rounded_full().bg(p.accent).w(relative(window.with_id("meetings.model_bar", |window| {
                                    motion::tween_value("w", frac as f32, motion::smooth(Duration::from_millis(500)), window, cx)
                                })))),
                        ),
                );
            } else if !ready && !recording {
                col = col.child(div().text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_muted).child(format!(
                    "The first recording downloads a speech model ({:.0} MB, once). After that, meetings are turned into text without leaving this computer.",
                    bytes / MB
                )));
            }
        }

        let pending: Vec<Value> = status
            .as_ref()
            .and_then(|s| s.get("pending").and_then(Value::as_array).cloned())
            .unwrap_or_default();
        if !pending.is_empty() {
            let total = pending.len();
            let mut card = list_card(&p);
            for (i, pm) in pending.iter().enumerate() {
                card = card.child(self.meetings_pending_row(pm, i + 1 == total, cx));
            }
            col = col.child(card);
        }

        match list {
            None => {
                col = col.child(div().w_full().py(px(40.)).flex().justify_center().child(div().text_size(px(12.5)).text_color(p.ink_faint).child("Loading…")));
            }
            Some(list) if list.is_empty() => {
                if !recording && pending.is_empty() {
                    let is_search = !query.is_empty();
                    let action = (!is_search).then(|| {
                        vbtn("meetings_empty_record", Some(IconName::Mic), "Record a meeting", VBtn::Secondary, starting, &p, cx, |this, _w, cx| {
                            this.meetings_start(cx)
                        })
                    });
                    col = col.child(self.empty_state(
                        IconName::AudioLines,
                        if is_search { "No meetings match that search" } else { "No meetings yet" },
                        if is_search {
                            ""
                        } else {
                            "Press record when a call or meeting starts. When you stop, zWork writes the summary, decisions and action items, with the full transcript below."
                        },
                        action,
                    ));
                }
            }
            Some(list) => {
                let total = list.len();
                let mut card = list_card(&p);
                for (i, m) in list.iter().enumerate() {
                    card = card.child(self.meetings_row(m, i + 1 == total, window, cx));
                }
                col = col.child(card);
            }
        }

        self.page_shell_full(
            "meetings_scroll",
            "Meetings",
            "Record a meeting and get notes with what was decided and who does what. Speech is turned into text on this computer.",
            actions,
            Some(toolbar),
            col.into_any_element(),
            window,
            cx,
        )
    }

    /// The recording in progress: the one loud thing on the page.
    fn meetings_live_card(&self, rec: &Rec, stopping: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let secs = (now_ms() - rec.started_at) / 1000;
        let hint = if rec.system_audio {
            "Hearing your microphone and what your computer plays, so both sides of a call are in the notes."
        } else {
            "Hearing your microphone. Other people on a call are picked up only if your speakers are loud enough for the microphone."
        };
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .w_full()
            .px(px(20.))
            .py(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(alpha(p.error, 0.30))
            .bg(alpha(p.error, 0.10))
            .child(breathe(div().flex_none().size(px(12.)).rounded_full().bg(p.error), "meetings_live_dot"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(220.))
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(12.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(if stopping { "Stopping…" } else { "Recording" }),
                            )
                            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(elapsed_label(secs))),
                    )
                    .child(div().text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_muted).child(hint)),
            )
            .child(vbtn("meetings_stop", Some(IconName::Square), "Stop and write notes", VBtn::Danger, stopping, &p, cx, |this, _w, cx| {
                this.meetings_stop(cx)
            }))
            .with_animation("meetings_live_in", Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |d, t| d.opacity(t).relative().top(px(2. * (1. - t))))
            .into_any_element()
    }

    /// While a meeting records, on every page (React's `RecordingIndicator`): the light, how long,
    /// a click to open Meetings, and Stop. In the sidebar; `compact` beside the window's search
    /// button while the sidebar is closed (just the light, the time and a Stop icon).
    pub(crate) fn meetings_indicator(&self, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (rec, stopping) = read(|s| (s.rec.clone(), s.stopping));
        let rec = rec?;
        let p = self.palette;
        let elapsed = elapsed_label((now_ms() - rec.started_at) / 1000);
        let label = if stopping { "Stopping the recording".to_string() } else { format!("Recording a meeting, {elapsed}") };
        let open = page::clickable(if compact { "rec_open_compact" } else { "rec_open" }, label.clone(), &p, cx, |this, window, cx| this.open_view(View::Meetings, window, cx))
            .flex()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .gap(px(if compact { 4. } else { 8. }))
            .child(breathe(div().flex_none().size(px(8.)).rounded_full().bg(p.error), if compact { "rec_dot_compact" } else { "rec_dot" }))
            .when(!compact, |d| d.child(div().min_w(px(0.)).truncate().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).child(if stopping { "Stopping…" } else { "Recording" })))
            .child(div().ml_auto().flex_none().text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(elapsed));
        let feel = Feel::new(motion::key("rec", "stop"), window, cx);
        let fx = feel.sample(window, cx);
        let stop = page::clickable(if compact { "rec_stop_compact" } else { "rec_stop" }, "Stop recording", &p, cx, |this, _w, cx| this.meetings_stop(cx))
            .on_hover(feel.on_hover())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .justify_center()
            .when(compact, |d| d.size(px(24.)).rounded(px(6.)))
            // The pill's 8px less the 4px around the button.
            .when(!compact, |d| d.h(px(28.)).px(px(8.)).rounded(px(4.)))
            .bg(fx.mix(motion::clear(alpha(p.error, 0.15)), alpha(p.error, 0.15)))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .when(stopping, |d| d.opacity(0.4).cursor_default())
            .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Stop recording").build(window, cx))
            .child(div().size(px(9.)).rounded(px(2.)).bg(p.error))
            .when(!compact, |d| d.child("Stop"));
        Some(
            div()
                .id(if compact { "rec_pill_compact" } else { "rec_pill" })
                .role(Role::Status)
                .aria_label(label)
                .flex()
                .items_center()
                .when(compact, |d| d.gap(px(4.)).h(px(28.)).pl(px(8.)).pr(px(2.)))
                .when(!compact, |d| d.gap(px(8.)).h(px(36.)).pl(px(10.)).pr(px(4.)))
                .rounded(px(8.))
                .border_1()
                .border_color(alpha(p.error, 0.30))
                .bg(alpha(p.error, 0.10))
                // The red, darkened until it reads at 4.5:1 on its tint (React's plain red doesn't).
                .text_color(super::group_bubbles::member_ink(p.error, super::group_bubbles::srgb_mix(if compact { p.paper } else { p.paper_sidebar }, p.error, 0.10), p.ink))
                .child(open)
                .child(stop)
                .with_animation(if compact { "rec_indicator_in_compact" } else { "rec_indicator_in" }, Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |d, t| d.opacity(t).relative().top(px(2. * (1. - t))))
                .into_any_element(),
        )
    }

    fn meetings_pending_row(&self, pm: &Value, last: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = crate::model::s(pm, "id");
        let busy = pending_busy(pm);
        let when = started_label(pm.get("started_at").and_then(Value::as_i64).unwrap_or(0));
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .w_full()
            .px(px(14.))
            .py(px(10.))
            .when(!last, |d| d.border_b_1().border_color(p.line_soft))
            .child(icon_tile_with(&p, IconName::AudioLines, if busy { Tone::Neutral } else { Tone::Warning }, false, busy.then(|| SharedString::from(format!("pending_breath_{id}")))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(format!("Recording from {when}")))
                    .child(div().text_size(px(12.)).text_color(p.ink_muted).child(pending_text(pm))),
            );
        if !busy {
            let retry_id = id.clone();
            row = row.child(vbtn(format!("meetings_retry_{id}"), Some(IconName::RotateCw), "Try again", VBtn::Secondary, false, &p, cx, move |this, _w, cx| {
                this.meetings_retry(&retry_id);
                cx.notify();
            }));
            let del_id = id.clone();
            row = row.child(ask_button(format!("meetings_pending_del_{id}"), "Delete", Confirm {
                title: "Delete this recording?".into(),
                body: "It hasn't been written up yet, so nothing of it stays.".into(),
                keep: "Keep recording".into(),
                confirm: "Delete recording".into(),
                action: act(move |this, _, cx| this.meetings_delete(&del_id, cx)),
            }, &p, cx));
        }
        row.into_any_element()
    }

    fn meetings_row(&self, m: &Value, last: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = crate::model::s(m, "id");
        let title = Some(crate::model::s(m, "title")).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "Meeting".into());
        let created = m.get("created_at").and_then(Value::as_i64).unwrap_or(0);
        let meta = Some(crate::model::s(m, "excerpt")).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| started_label(created));
        let open_id = id.clone();
        let group = SharedString::from(format!("meeting_row_{id}"));
        let hover = crate::ui::page::row_feel(group.clone(), window, cx).on_hover();
        let mut row = div()
            .id(group.clone())
            .on_hover(hover)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .w_full()
            .px(px(14.))
            .py(px(10.))
            .when(!last, |d| d.border_b_1().border_color(p.line_soft))
            .child(icon_tile(&p, IconName::AudioLines, Tone::Neutral, false))
            .child(
                div()
                    .id(SharedString::from(format!("meetings_open_{id}")))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.meetings_show(&open_id, cx)))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).whitespace_nowrap().text_ellipsis().child(title.clone()))
                    .child(div().text_size(px(12.)).text_color(p.ink_muted).whitespace_nowrap().text_ellipsis().child(meta)),
            );
        // As in React: the delete button shows on hover or keyboard focus, before the time.
        let question = delete_question(&title, id.clone());
        row = row.child(crate::ui::page::row_icon(format!("meetings_del_{id}"), IconName::Trash, "Delete meeting", group, &p, window, cx, move |this, _w, cx| this.ask(question.clone(), cx)));
        if created > 0 {
            row = row.child(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child(crate::ui::page::time_ago_short(created)));
        }
        row.into_any_element()
    }

    /// One meeting's notes: read them, edit them, ask about them, delete.
    fn render_meeting(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (id, meeting, missing, editing, save) = read(|s| (s.open_id.clone().unwrap_or_default(), s.open.clone(), s.open_missing, s.editing, s.save));
        let mut bar = div().flex().flex_row().flex_wrap().items_center().gap(px(8.)).w_full().mb(px(12.)).child(vbtn(
            "meetings_back",
            Some(IconName::ArrowLeft),
            "All meetings",
            VBtn::Ghost,
            false,
            &p,
            cx,
            |this, _w, cx| this.meetings_back(cx),
        ));
        bar = bar.child(div().flex_1());

        let content: AnyElement = if missing {
            self.empty_state(IconName::AudioLines, "This meeting isn't here any more", "It may have been deleted.", None)
        } else if let Some(m) = meeting {
            let title = crate::model::s(&m, "title");
            if editing || save != Save::Idle {
                let label = match save {
                    Save::Saving => "Saving…",
                    Save::Failed => "Couldn't save. Check that zWork is running, then press Done again.",
                    Save::Idle => "",
                };
                bar = bar.child(div().flex_none().text_size(px(11.5)).text_color(if save == Save::Failed { p.error } else { p.ink_muted }).child(label));
            }
            if editing {
                bar = bar.child(vbtn("meetings_done", Some(IconName::Check), "Done", VBtn::Primary, false, &p, cx, |this, _w, cx| {
                    this.meetings_save(true, cx)
                }));
            } else {
                bar = bar.child(vbtn("meetings_edit", Some(IconName::PenLine), "Edit notes", VBtn::Secondary, false, &p, cx, |this, window, cx| {
                    this.meetings_edit(window, cx)
                }));
                let ask_title = title.clone();
                bar = bar.child(vbtn(
                    "meetings_ask",
                    Some(IconName::MessageSquarePlus),
                    "Ask zWork about this",
                    VBtn::Secondary,
                    false,
                    &p,
                    cx,
                    move |this, window, cx| this.meetings_ask(ask_title.clone(), window, cx),
                ));
            }
            bar = bar.child(ask_button("meetings_open_del", "Delete", delete_question(&title, id.clone()), &p, cx));

            let mut card = div().flex().flex_col().w_full().rounded(px(16.)).border_1().border_color(p.line).bg(p.paper_raised).px(px(24.)).py(px(20.));
            let editors = EDITORS.with(|e| e.borrow().clone());
            match (editing, editors) {
                (true, Some((t, b))) => {
                    card = card
                        .child(
                            gpui_kit::component::input::Input::new(&t)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .cleanable(false),
                        )
                        .child(
                            div()
                                .mt(px(12.))
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(p.line)
                                .w_full()
                                .child(gpui_kit::component::input::Textarea::new(&b).bordered(false).h(px(420.))),
                        );
                }
                _ => {
                    card = card.child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(title));
                    if let Some(cal) = m.get("meeting").filter(|c| !c.is_null()) {
                        card = card.child(
                            div()
                                .mt(px(4.))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(widgets::icon(IconName::CalendarDays, p.ink_muted, 14.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(p.ink_muted)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(format!("From your calendar: {}", crate::model::s(cal, "title"))),
                                ),
                        );
                    }
                    let body = crate::model::s(&m, "body");
                    card = card.child(div().mt(px(12.)).w_full().child(crate::ui::markdown_view::render_markdown(
                        &body,
                        &p,
                        &format!("meeting_{id}"),
                        None,
                        window,
                        cx,
                    )));
                }
            }
            card.into_any_element()
        } else {
            div().w_full().py(px(40.)).flex().justify_center().child(div().text_size(px(12.5)).text_color(p.ink_faint).child("Loading…")).into_any_element()
        };

        let col = div().flex().flex_col().w_full().child(bar).child(content);
        self.page_shell_full("meeting_scroll", "Meetings", "", None, None, col.into_any_element(), window, cx)
    }
}

fn list_card(p: &Palette) -> Div {
    div().flex().flex_col().w_full().rounded(px(16.)).border_1().border_color(p.line).bg(p.paper_raised).overflow_hidden()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{elapsed_label, pending_busy, pending_text, status_moving};
    use serde_json::json;

    #[test]
    fn pending_lines() {
        assert!(pending_busy(&json!({"stage": "writing"})));
        assert!(!pending_busy(&json!({"stage": "failed"})));
        assert!(!pending_busy(&json!({"stage": null})));
        assert_eq!(pending_text(&json!({"stage": "transcribing", "progress": 40})), "Turning speech into text, 40%");
        assert_eq!(pending_text(&json!({"stage": "transcribing", "progress": null})), "Turning speech into text");
        assert_eq!(pending_text(&json!({"stage": "failed", "error": "No speech was heard."})), "No speech was heard.");
        assert_eq!(pending_text(&json!({"stage": "failed", "error": null})), "The notes couldn't be written.");
        assert_eq!(pending_text(&json!({"stage": null})), "zWork closed before the notes were written.");
    }

    #[test]
    fn polls_only_while_something_moves() {
        let idle = json!({"recording": null, "pending": [{"stage": "failed"}], "model": {"download": {"active": false}}});
        assert!(!status_moving(&idle));
        assert!(status_moving(&json!({"recording": {"id": "a"}, "pending": []})));
        assert!(status_moving(&json!({"recording": null, "pending": [{"stage": "transcribing"}]})));
        assert!(status_moving(&json!({"recording": null, "pending": [], "model": {"download": {"active": true}}})));
    }

    #[test]
    fn clock() {
        assert_eq!(elapsed_label(0), "0:00");
        assert_eq!(elapsed_label(247), "4:07");
        assert_eq!(elapsed_label(3729), "1:02:09");
        assert_eq!(elapsed_label(-5), "0:00");
    }
}
