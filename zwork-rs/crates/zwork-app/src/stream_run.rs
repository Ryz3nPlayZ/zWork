//! Keeps a chat reply alive when the connection drops. The backend keeps the
//! turn running; we re-attach to it from the last event we saw instead of
//! sending the message again (which would start a second, billed run).

use std::time::Duration;

use serde_json::{json, Value};

use crate::api::Api;
use crate::app::AppEvent;

/// How many reconnects to try in a row before showing an error.
const MAX_ATTEMPTS: u32 = 5;
const LOST: &str = "zWork lost track of this reply. Try again.";

/// What we know about one reply's stream: which chat it is, how far we got.
pub struct Resume {
    chat_id: Option<String>,
    last_seq: Option<i64>,
    ended: bool,
}

impl Resume {
    pub fn new(chat_id: Option<String>, last_seq: Option<i64>) -> Self {
        Resume { chat_id: chat_id.filter(|c| !c.starts_with("tmp_")), last_seq, ended: false }
    }

    /// Notes an event. False means skip it: a replay of something already shown.
    pub fn accept(&mut self, ev: &Value) -> bool {
        let ty = ev.get("type").and_then(Value::as_str).unwrap_or("");
        if ty == "chat" {
            if let Some(id) = ev.get("id").and_then(Value::as_str).filter(|i| !i.starts_with("tmp_")) {
                self.chat_id = Some(id.to_string());
            }
        }
        if let Some(seq) = ev.get("seq").and_then(Value::as_i64) {
            if self.last_seq.is_some_and(|last| seq <= last) {
                return false;
            }
            self.last_seq = Some(seq);
        }
        if matches!(ty, "done" | "end" | "error") {
            self.ended = true;
        }
        true
    }

    /// The reply finished (or failed for real): nothing left to re-attach to.
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Where to resume: after the last event seen, or from the start if none.
    pub fn after(&self) -> i64 {
        self.last_seq.unwrap_or(-1)
    }
}

/// The `run_state` header of a re-attached stream: is the run still alive?
fn run_state(ev: &Value) -> Option<bool> {
    (ev.get("type").and_then(Value::as_str) == Some("run_state"))
        .then(|| ev.get("live").and_then(Value::as_bool).unwrap_or(false))
}

/// Did the saved chat end with an answer? (If the last message is still the
/// user's, the run died before replying and the chat is not finished.)
fn reply_saved(chat: &Value) -> bool {
    chat.get("messages")
        .and_then(Value::as_array)
        .and_then(|m| m.last())
        .and_then(|m| m.get("role"))
        .and_then(Value::as_str)
        == Some("assistant")
}

/// Pause before reconnect number `attempt` (1-based): 1 s, 2 s, ... up to 5 s.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(u64::from(attempt.clamp(1, 5)))
}

/// Is this chat's run still going on the backend?
pub async fn is_live(api: &Api, chat_id: &str, after: i64) -> bool {
    match api.open_live_stream(chat_id, Some(after)).await {
        Ok(mut s) => s.next_event().await.as_ref().and_then(run_state) == Some(true),
        Err(_) => false,
    }
}

pub enum Start {
    /// Send a message and stream the reply.
    Post(Value),
    /// Pick up a run that's already going, after event `after`.
    Attach { chat_id: String, after: i64 },
}

/// Streams a reply to the app and reconnects when the connection drops.
pub async fn run(api: Api, tx: async_channel::Sender<AppEvent>, key: String, start: Start) {
    let send = |event: Value| {
        let tx = tx.clone();
        let key = key.clone();
        async move { tx.send(AppEvent::Stream { key, event }).await.is_ok() }
    };
    let close = |error: Option<String>| {
        let tx = tx.clone();
        let key = key.clone();
        async move {
            let _ = tx.send(AppEvent::StreamClosed { key, error }).await;
        }
    };

    let (mut st, mut stream) = match start {
        Start::Post(body) => {
            let chat_id = body.get("chat_id").and_then(Value::as_str).map(str::to_string);
            match api.open_chat_stream(body).await {
                Ok(s) => (Resume::new(chat_id, None), Some(s)),
                Err(e) => {
                    let msg = format!("zWork couldn't start this reply: {}", crate::app::api_error_text(&e));
                    send(json!({ "type": "error", "text": msg })).await;
                    close(Some(msg)).await;
                    return;
                }
            }
        }
        Start::Attach { chat_id, after } => {
            let s = api.open_live_stream(&chat_id, Some(after)).await.ok();
            (Resume::new(Some(chat_id), Some(after)), s)
        }
    };

    let mut attempt = 0u32;
    loop {
        let mut gone = false;
        if let Some(s) = stream.as_mut() {
            while let Some(ev) = s.next_event().await {
                match run_state(&ev) {
                    Some(true) => continue,
                    Some(false) => {
                        gone = true;
                        break;
                    }
                    None => {}
                }
                if !st.accept(&ev) {
                    continue;
                }
                attempt = 0;
                if !send(ev).await {
                    return;
                }
            }
        }
        if st.ended() {
            close(None).await;
            return;
        }
        // The backend says the run is over and we missed the end (it finished
        // while we were offline): load the saved chat instead of calling it lost.
        if gone {
            if let Some(chat_id) = st.chat_id.clone() {
                if let Ok(chat) = api.get_chat(&chat_id).await {
                    if reply_saved(&chat) {
                        let _ = tx.send(AppEvent::ChatLoaded { key: chat_id, chat }).await;
                        close(None).await;
                        return;
                    }
                }
            }
        }
        // Dropped without an end. Without a chat id there is nothing to
        // re-attach to, and re-sending could start a second run.
        let Some(chat_id) = st.chat_id.clone().filter(|_| !gone && attempt < MAX_ATTEMPTS) else {
            send(json!({ "type": "error", "text": LOST })).await;
            close(Some(LOST.to_string())).await;
            return;
        };
        attempt += 1;
        send(json!({
            "type": "status",
            "text": format!("Lost connection. Reconnecting (attempt {attempt}/{MAX_ATTEMPTS})..."),
        }))
        .await;
        tokio::time::sleep(backoff(attempt)).await;
        stream = api.open_live_stream(&chat_id, Some(st.after())).await.ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(ty: &str, seq: Option<i64>) -> Value {
        let mut v = json!({ "type": ty });
        if let Some(s) = seq {
            v["seq"] = json!(s);
        }
        v
    }

    #[test]
    fn replayed_events_are_skipped_and_new_ones_kept() {
        let mut st = Resume::new(Some("c1".into()), None);
        assert!(st.accept(&ev("delta", Some(0))));
        assert!(st.accept(&ev("delta", Some(1))));
        assert_eq!(st.after(), 1);
        // The re-attach replays from seq 0 again: nothing is shown twice.
        assert!(!st.accept(&ev("delta", Some(0))));
        assert!(!st.accept(&ev("delta", Some(1))));
        assert!(st.accept(&ev("delta", Some(2))));
        assert_eq!(st.after(), 2);
    }

    #[test]
    fn events_without_a_seq_always_pass() {
        let mut st = Resume::new(None, None);
        assert!(st.accept(&ev("status", None)));
        assert!(st.accept(&ev("status", None)));
    }

    #[test]
    fn resume_starts_from_the_beginning_when_nothing_was_seen() {
        assert_eq!(Resume::new(Some("c1".into()), None).after(), -1);
        assert_eq!(Resume::new(Some("c1".into()), Some(7)).after(), 7);
    }

    #[test]
    fn chat_id_comes_from_the_chat_event_and_never_a_placeholder() {
        let mut st = Resume::new(Some("tmp_abc".into()), None);
        assert!(st.chat_id.is_none());
        st.accept(&json!({ "type": "chat", "id": "tmp_x" }));
        assert!(st.chat_id.is_none());
        st.accept(&json!({ "type": "chat", "id": "real1" }));
        assert_eq!(st.chat_id.as_deref(), Some("real1"));
    }

    #[test]
    fn done_end_and_error_finish_the_reply() {
        for ty in ["done", "end", "error"] {
            let mut st = Resume::new(Some("c1".into()), None);
            assert!(!st.ended());
            st.accept(&ev(ty, Some(3)));
            assert!(st.ended());
        }
    }

    #[test]
    fn run_state_header_says_if_the_run_is_alive() {
        assert_eq!(run_state(&json!({ "type": "run_state", "live": true })), Some(true));
        assert_eq!(run_state(&json!({ "type": "run_state", "live": false })), Some(false));
        assert_eq!(run_state(&ev("delta", Some(1))), None);
    }

    #[test]
    fn backoff_grows_then_stops_at_five_seconds() {
        assert_eq!(backoff(1), Duration::from_secs(1));
        assert_eq!(backoff(3), Duration::from_secs(3));
        assert_eq!(backoff(9), Duration::from_secs(5));
    }

    #[test]
    fn a_saved_answer_means_the_run_finished() {
        let done = json!({ "messages": [{ "role": "user" }, { "role": "assistant" }] });
        let died = json!({ "messages": [{ "role": "user" }] });
        assert!(reply_saved(&done));
        assert!(!reply_saved(&died));
        assert!(!reply_saved(&json!({})));
    }
}
