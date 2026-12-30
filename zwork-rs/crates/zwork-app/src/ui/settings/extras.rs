//! Smaller Settings pieces that mirror React's Settings.tsx. Privacy: "What
//! zWork learned" (LearnRows). Usage: Stripe checkout / portal.
//!
//! The state behind these, the plans and models in `models.rs` and "Send logs"
//! in `about.rs` lives here, like `memory.rs`; each piece loads the first time
//! its page renders after the page was opened from the sub-nav.

use std::future::Future;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::app::AppEvent;
use crate::runtime::runtime;

/// "What zWork learned" hint for a note count.
pub(crate) fn lessons_hint(count: u64) -> String {
    match count {
        0 => "Nothing yet.".into(),
        1 => "1 note. You can read it, change it or delete it.".into(),
        n => format!("{n} notes. You can read them, change them or delete them."),
    }
}

/// A Stripe URL from a billing answer; anything that isn't https is dropped.
pub(crate) fn billing_url(v: &Value) -> Option<String> {
    v.get("url").and_then(Value::as_str).filter(|u| u.starts_with("https://")).map(str::to_string)
}

pub(super) fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

pub(super) struct State {
    pub(super) chatgpt: Option<Value>,
    pub(super) chatgpt_asked: bool,
    pub(super) chatgpt_busy: bool,
    pub(super) chatgpt_error: Option<String>,
    pub(super) chatgpt_polling: bool,
    /// (app, its models once it has answered).
    pub(super) other_app_models: Option<(String, Option<Vec<Value>>)>,
    pub(super) other_app_error: Option<String>,
    pub(super) integrations: Option<Vec<Value>>,
    pub(super) integrations_asked: bool,
    /// None until loaded (or while the credential isn't ollama).
    pub(super) ollama: Option<Result<Vec<String>, String>>,
    pub(super) ollama_loading: bool,
    pub(super) ollama_pulling: bool,
    pub(super) ollama_progress: String,
    /// (credential, its catalog models).
    pub(super) catalog_models: Option<(String, Vec<Value>)>,
    /// (path, count) and the learn setting it was read for.
    pub(super) lessons: Option<(String, u64)>,
    pub(super) lessons_for: Option<bool>,
    pub(super) lessons_error: Option<String>,
    pub(super) logs_sending: bool,
    pub(super) logs_code: Option<String>,
    pub(super) logs_error: Option<String>,
    pub(super) billing_busy: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    chatgpt: None,
    chatgpt_asked: false,
    chatgpt_busy: false,
    chatgpt_error: None,
    chatgpt_polling: false,
    other_app_models: None,
    other_app_error: None,
    integrations: None,
    integrations_asked: false,
    ollama: None,
    ollama_loading: false,
    ollama_pulling: false,
    ollama_progress: String::new(),
    catalog_models: None,
    lessons: None,
    lessons_for: None,
    lessons_error: None,
    logs_sending: false,
    logs_code: None,
    logs_error: None,
    billing_busy: false,
});

pub(super) fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Opening a page from the sub-nav reads its status afresh, like a React remount.
pub(crate) fn reset() {
    with(|s| {
        s.chatgpt_asked = false;
        s.integrations_asked = false;
        s.other_app_models = None;
        s.other_app_error = None;
        s.lessons_for = None;
        s.logs_code = None;
        s.logs_error = None;
    });
}

impl Root {
    /// Runs `job` on the runtime; the page re-renders each time it pings and when it ends.
    pub(super) fn extras_run<F, Fut>(&self, cx: &mut Context<Self>, job: F)
    where
        F: FnOnce(crate::api::Api, async_channel::Sender<()>) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let (tx, rx) = async_channel::unbounded();
        let fut = job(self.api.clone(), tx.clone());
        runtime().spawn(async move {
            fut.await;
            let _ = tx.send(()).await;
        });
        cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                if this.update(cx, |_root, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    // -- Privacy: what zWork learned ------------------------------------------

    fn lessons_load(&self, learn: bool, cx: &mut Context<Self>) {
        with(|s| s.lessons_for = Some(learn));
        self.extras_run(cx, |api, _ping| async move {
            let r = api.get("/api/lessons").await.ok().map(|v| (str_of(&v, "path"), v.get("count").and_then(Value::as_u64).unwrap_or(0)));
            with(|s| s.lessons = r);
        });
    }

    fn lessons_clear(&self, cx: &mut Context<Self>) {
        let learn = self.settings.get("learn_from_runs").and_then(Value::as_bool).unwrap_or(false);
        self.extras_run(cx, move |api, _ping| async move {
            let ok = api.delete("/api/lessons").await.is_ok();
            with(|s| s.lessons_error = (!ok).then(|| "Couldn't delete it. Try again.".into()));
        });
        self.lessons_load(learn, cx);
    }

    /// Privacy: "What zWork learned", shown while learning is on or notes exist.
    pub(super) fn lessons_row(&self, learn: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if with(|s| s.lessons_for) != Some(learn) {
            self.lessons_load(learn, cx);
        }
        let (lessons, error) = with(|s| (s.lessons.clone(), s.lessons_error.clone()));
        let (path, count) = lessons.unwrap_or_default();
        if !learn && count == 0 {
            return None;
        }
        let p = self.palette;
        let mut controls: Vec<AnyElement> = vec![widgets::button("lessons_show", "Show the file", BtnKind::Secondary, &p, count == 0, cx, move |this, _w, cx| {
            this.open_file(&path, true, cx)
        })];
        if count > 0 {
            controls.push(ask_button("lessons_delete", "Delete", Confirm {
                title: "Delete what zWork learned?".into(),
                body: "What it picked up from your chats is deleted for good. Your chats stay.".into(),
                keep: "Keep it".into(),
                confirm: "Delete it".into(),
                action: act(|this, _, cx| {
                    this.lessons_clear(cx)
                }),
            }, &p, cx));
        }
        let hint = error.unwrap_or_else(|| lessons_hint(count));
        Some(self.setting_row("What zWork learned", &hint, div().flex().flex_row().gap(px(6.)).children(controls).into_any_element()))
    }

    // -- Usage: Stripe ---------------------------------------------------------

    pub(crate) fn billing_busy(&self) -> bool {
        with(|s| s.billing_busy)
    }

    /// Opens Stripe checkout (`upgrade`) or the billing portal in the browser. Card details stay with Stripe.
    pub(crate) fn billing_open(&self, upgrade: bool, cx: &mut Context<Self>) {
        let token = self.prefs.cloud_token.clone();
        if token.is_empty() {
            let _ = open_url(&format!("{}/plan", crate::api::WEB_APP_BASE));
            return;
        }
        if with(|s| std::mem::replace(&mut s.billing_busy, true)) {
            return;
        }
        let cloud = self.cloud.clone();
        let tx = self.tx.clone();
        self.extras_run(cx, move |_api, _ping| async move {
            let r = if upgrade { cloud.billing_checkout(&token, "pro", false).await } else { cloud.billing_portal(&token).await };
            let opened = r.as_ref().ok().and_then(billing_url).is_some_and(|u| open_url(&u).is_ok());
            with(|s| s.billing_busy = false);
            if !opened {
                let msg = match r {
                    Err(e) => crate::cloud_auth::cloud_error_text(&e),
                    Ok(_) => "Couldn't open billing. Try again.".into(),
                };
                let _ = tx.send(AppEvent::Toast(msg)).await;
            }
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn lessons_hint_counts() {
        assert_eq!(lessons_hint(0), "Nothing yet.");
        assert_eq!(lessons_hint(1), "1 note. You can read it, change it or delete it.");
        assert_eq!(lessons_hint(3), "3 notes. You can read them, change them or delete them.");
    }

    #[test]
    fn billing_url_only_takes_https() {
        assert_eq!(billing_url(&json!({ "url": "https://checkout.stripe.com/x" })).as_deref(), Some("https://checkout.stripe.com/x"));
        assert_eq!(billing_url(&json!({ "url": "javascript:alert(1)" })), None);
        assert_eq!(billing_url(&json!({})), None);
    }
}
