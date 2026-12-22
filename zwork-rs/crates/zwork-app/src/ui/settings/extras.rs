//! Smaller Settings pieces that mirror React's Settings.tsx:
//! Models: "Use your ChatGPT subscription" (ChatGptPlan.tsx), "Accounts on this
//! computer" (AiAppsSection), Ollama's installed models and pull, and model
//! suggestions from the provider catalog. Privacy: "What zWork learned"
//! (LearnRows). Help: "Send logs" (LogsRow). Usage: Stripe checkout / portal.
//!
//! State lives here, like `memory.rs`; each piece loads the first time its page
//! renders after the page was opened from the sub-nav.

use std::future::Future;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::connectors::{error_line, muted};
use super::*;
use crate::app::{api_error_text, AppEvent};
use crate::runtime::runtime;
use crate::ui::views::{ui_expanded, ui_set_expanded};

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

/// One Ollama pull record as a progress line, like `pullOllamaModel` in Settings.tsx.
pub(crate) fn pull_progress(rec: &Value) -> String {
    if let Some(e) = rec.get("error").and_then(Value::as_str) {
        return format!("Failed: {e}");
    }
    let status = rec.get("status").and_then(Value::as_str).unwrap_or("");
    if status == "success" {
        return "Done".into();
    }
    match (rec.get("total").and_then(Value::as_f64), rec.get("completed").and_then(Value::as_f64)) {
        (Some(total), Some(done)) if total > 0.0 => format!("{status} {}%", (done / total * 100.0).round() as i64),
        (Some(_), Some(_)) => format!("{status} 0%"),
        _ => status.to_string(),
    }
}

/// `/api/ollama/models` answer: the installed model ids, or the error it reported.
pub(crate) fn ollama_models(v: &Value) -> Result<Vec<String>, String> {
    if let Some(e) = v.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
        return Err(e.to_string());
    }
    Ok(v.get("models").and_then(Value::as_array).into_iter().flatten().filter_map(|m| m.get("id").and_then(Value::as_str)).map(str::to_string).collect())
}

/// Catalog models whose id or name contains what's typed in Model ID: (id, name).
pub(crate) fn catalog_matches(models: &[Value], typed: &str, limit: usize) -> Vec<(String, String)> {
    let q = typed.trim().to_lowercase();
    models
        .iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(Value::as_str)?.to_string();
            let name = m.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or(&id).to_string();
            (q.is_empty() || id.to_lowercase().contains(&q) || name.to_lowercase().contains(&q)).then_some((id, name))
        })
        .take(limit)
        .collect()
}

/// The ChatGPT card's badge and line for a state, as ChatGptPlan.tsx words them.
pub(crate) fn chatgpt_copy(state: &str, email: &str) -> (Option<(&'static str, Tone)>, String) {
    match state {
        "connected" => (
            Some(("Connected", Tone::Success)),
            format!(
                "{}Pick a model marked \u{201c}Your ChatGPT plan\u{201d} under the message box. Those messages don't use your zWork allowance. Scheduled tasks use your other models.",
                if email.is_empty() { String::new() } else { format!("Signed in as {email}. ") }
            ),
        ),
        "signing_in" => (None, "Finish signing in in your browser.".into()),
        "plan_off" => (Some(("Permission needed", Tone::Warning)), "You're signed in, but zWork isn't allowed to use your plan yet.".into()),
        _ => (Some(("Signed out", Tone::Neutral)), "Run zWork on the ChatGPT plan you already pay for. Those messages don't use your zWork allowance.".into()),
    }
}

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

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

struct State {
    chatgpt: Option<Value>,
    chatgpt_asked: bool,
    chatgpt_busy: bool,
    chatgpt_error: Option<String>,
    chatgpt_polling: bool,
    integrations: Option<Vec<Value>>,
    integrations_asked: bool,
    /// None until loaded (or while the credential isn't ollama).
    ollama: Option<Result<Vec<String>, String>>,
    ollama_loading: bool,
    ollama_pulling: bool,
    ollama_progress: String,
    /// (credential, its catalog models).
    catalog_models: Option<(String, Vec<Value>)>,
    /// (path, count) and the learn setting it was read for.
    lessons: Option<(String, u64)>,
    lessons_for: Option<bool>,
    lessons_error: Option<String>,
    logs_sending: bool,
    logs_code: Option<String>,
    logs_error: Option<String>,
    billing_busy: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    chatgpt: None,
    chatgpt_asked: false,
    chatgpt_busy: false,
    chatgpt_error: None,
    chatgpt_polling: false,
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

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Opening a page from the sub-nav reads its status afresh, like a React remount.
pub(crate) fn reset() {
    with(|s| {
        s.chatgpt_asked = false;
        s.integrations_asked = false;
        s.lessons_for = None;
        s.logs_code = None;
        s.logs_error = None;
    });
}

fn chatgpt_state(v: &Option<Value>) -> String {
    v.as_ref().map(|v| str_of(v, "state")).filter(|s| !s.is_empty()).unwrap_or_else(|| "signed_out".into())
}

thread_local! {
    static PULL_INPUT: RefCell<Option<Entity<InputState>>> = const { RefCell::new(None) };
}

fn pull_input(window: &mut Window, cx: &mut Context<Root>) -> Entity<InputState> {
    if let Some(i) = PULL_INPUT.with(|i| i.borrow().clone()) {
        return i;
    }
    let i = cx.new(|cx| InputState::new(window, cx).placeholder("Pull a model, e.g. llama3.2"));
    cx.observe(&i, |_this, _e, cx| cx.notify()).detach();
    PULL_INPUT.with(|x| *x.borrow_mut() = Some(i.clone()));
    i
}

impl Root {
    /// Runs `job` on the runtime; the page re-renders each time it pings and when it ends.
    fn extras_run<F, Fut>(&self, cx: &mut Context<Self>, job: F)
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

    // -- ChatGPT plan -------------------------------------------------------

    fn chatgpt_load(&self, cx: &mut Context<Self>) {
        with(|s| s.chatgpt_asked = true);
        let tx = self.tx.clone();
        self.extras_run(cx, move |api, _ping| async move {
            let Ok(v) = api.get("/api/chatgpt").await else { return };
            let key = |v: &Option<Value>| (chatgpt_state(v), v.as_ref().and_then(|v| v.get("models")).and_then(Value::as_u64));
            let changed = with(|s| {
                let had = s.chatgpt.is_some();
                let changed = had && key(&s.chatgpt) != key(&Some(v.clone()));
                s.chatgpt = Some(v);
                changed
            });
            // Connecting or disconnecting changes the model list.
            if changed {
                let (settings, providers) = tokio::join!(api.settings(), api.providers());
                let _ = tx
                    .send(AppEvent::SettingsUpdated { settings: settings.map_err(|e| api_error_text(&e)), providers: providers.map_err(|e| api_error_text(&e)), note: None })
                    .await;
            }
        });
    }

    /// The sign-in finishes in the browser, so check every 2 s while it's pending and this page is open.
    fn chatgpt_poll(&self, cx: &mut Context<Self>) {
        if with(|s| std::mem::replace(&mut s.chatgpt_polling, true)) {
            return;
        }
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let go = this
                .update(cx, |root, cx| {
                    let on = root.view == View::Settings && root.settings_tab == SettingsTab::Models && with(|s| chatgpt_state(&s.chatgpt) == "signing_in");
                    if on {
                        root.chatgpt_load(cx);
                    }
                    on
                })
                .unwrap_or(false);
            if !go {
                with(|s| s.chatgpt_polling = false);
                break;
            }
        })
        .detach();
    }

    fn chatgpt_action(&self, sign_in: bool, cx: &mut Context<Self>) {
        with(|s| {
            s.chatgpt_busy = true;
            s.chatgpt_error = None;
        });
        self.extras_run(cx, move |api, _ping| async move {
            let r = if sign_in { api.post("/api/chatgpt/sign-in", json!({})).await } else { api.post("/api/chatgpt/sign-out", json!({})).await };
            let ok = match r {
                Ok(v) if sign_in => match v.get("url").and_then(Value::as_str) {
                    Some(u) => open_url(u).is_ok(),
                    None => false,
                },
                Ok(_) => true,
                Err(_) => false,
            };
            let status = api.get("/api/chatgpt").await.ok();
            with(|s| {
                s.chatgpt_busy = false;
                if !ok {
                    s.chatgpt_error = Some("That didn't work. Try again.".into());
                }
                if status.is_some() {
                    s.chatgpt = status;
                }
            });
        });
        cx.notify();
    }

    /// Models: "Use your ChatGPT subscription". None while the feature is off.
    pub(super) fn chatgpt_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !with(|s| s.chatgpt_asked) {
            self.chatgpt_load(cx);
        }
        let (status, busy, error) = with(|s| (s.chatgpt.clone(), s.chatgpt_busy, s.chatgpt_error.clone()));
        let status = status?;
        if !status.get("available").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let state = chatgpt_state(&Some(status.clone()));
        if state == "signing_in" {
            self.chatgpt_poll(cx);
        }
        let p = self.palette;
        let (badge_of, text) = chatgpt_copy(&state, &str_of(&status, "email"));
        let error = error.or_else(|| Some(str_of(&status, "error")).filter(|e| !e.is_empty()));
        let btn = |id: &'static str, label: &'static str, kind: BtnKind, sign_in: bool, cx: &mut Context<Self>| {
            widgets::button(id, label, kind, &p, busy, cx, move |this, _w, cx| this.chatgpt_action(sign_in, cx))
        };
        let mut actions: Vec<AnyElement> = Vec::new();
        match state.as_str() {
            "signed_out" => actions.push(btn("chatgpt_connect", "Continue with ChatGPT", BtnKind::Primary, true, cx)),
            "signing_in" => {
                actions.push(btn("chatgpt_reopen", "Open sign-in again", BtnKind::Secondary, true, cx));
                actions.push(btn("chatgpt_cancel", "Cancel", BtnKind::Secondary, false, cx));
            }
            "plan_off" => actions.push(btn("chatgpt_allow", "Allow plan use", BtnKind::Primary, true, cx)),
            _ => actions.push(widgets::button("chatgpt_usage", "Manage usage", BtnKind::Secondary, &p, false, cx, |_this, _w, _cx| {
                let _ = open_url("https://chatgpt.com/settings/usage");
            })),
        }
        if state == "connected" || state == "plan_off" {
            actions.extend(confirm_action_button("chatgpt_disconnect".into(), "chatgpt_disconnect".into(), "Disconnect", "Yes, disconnect", &p, cx, |this, _w, cx| {
                this.chatgpt_action(false, cx)
            }));
        }
        let mut card = settings_card(&p).py(px(14.)).gap(px(8.)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child("Use your ChatGPT subscription"))
                .when_some(badge_of, |d, (label, tone)| d.child(badge(&p, label, tone))),
        );
        card = card.child(muted(&p, text));
        if let Some(e) = error {
            card = card.child(error_line(&p, e));
        }
        card = card
            .child(div().flex().flex_row().flex_wrap().items_center().gap(px(8.)).children(actions))
            .child(divider(&p))
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(p.ink_faint)
                    .child("Claude Pro and Max plans only work in Anthropic's own apps. To use Claude here, add your Claude key under Provider API keys."),
            );
        Some(card.into_any_element())
    }

    // -- Accounts on this computer -------------------------------------------

    fn integrations_load(&self, cx: &mut Context<Self>) {
        with(|s| s.integrations_asked = true);
        self.extras_run(cx, |api, _ping| async move {
            if let Ok(v) = api.get("/api/integrations").await {
                with(|s| s.integrations = Some(v.get("integrations").and_then(Value::as_array).cloned().unwrap_or_default()));
            }
        });
    }

    /// Models: AI accounts zWork can reuse here, like React's AiAppsSection.
    pub(super) fn ai_apps_card(&self, cx: &mut Context<Self>) -> Div {
        if !with(|s| s.integrations_asked) {
            self.integrations_load(cx);
        }
        let p = self.palette;
        let use_claude = self.settings.get("use_claude_code_config").and_then(Value::as_bool).unwrap_or(false);
        let mut card = settings_card(&p).child(self.settings_toggle_row(
            "set_use_claude_config",
            "Use the Claude account on this computer",
            "If you're already signed in to Claude here and haven't added a key, zWork can use that account.",
            "use_claude_code_config",
            use_claude,
            cx,
        ));
        match with(|s| s.integrations.clone()) {
            None => card = card.child(divider(&p)).child(div().py(px(12.)).child(muted(&p, "Looking…"))),
            Some(list) if list.is_empty() => card = card.child(divider(&p)).child(div().py(px(12.)).child(muted(&p, "No AI apps found on this computer."))),
            Some(list) => {
                for i in list {
                    let reuse = i.get("can_reuse_credentials").and_then(Value::as_bool).unwrap_or(false);
                    let found = i.get("detected").and_then(Value::as_bool).unwrap_or(false);
                    let (label, tone) = if reuse {
                        ("Connected", Tone::Success)
                    } else if found {
                        ("Found", Tone::Neutral)
                    } else {
                        ("Not installed", Tone::Neutral)
                    };
                    let detail = ai_app_detail(&str_of(&i, "id"), found, reuse);
                    card = card.child(divider(&p)).child(self.setting_row(&str_of(&i, "name"), detail, badge(&p, label, tone)));
                }
            }
        }
        card.child(divider(&p)).child(div().flex().flex_row().justify_end().w_full().py(px(10.)).child(widgets::button(
            "ai_apps_refresh",
            "Check again",
            BtnKind::Secondary,
            &p,
            false,
            cx,
            |this, _w, cx| this.integrations_load(cx),
        )))
    }

    // -- Add a model: Ollama and catalog suggestions -------------------------

    fn ollama_load(&self, cx: &mut Context<Self>) {
        let base = self.cm_base_url.read(cx).value().trim().to_string();
        let key = self.cm_api_key.read(cx).value().trim().to_string();
        with(|s| s.ollama_loading = true);
        self.extras_run(cx, move |api, _ping| async move {
            let r = match api.post("/api/ollama/models", json!({ "base_url": base, "api_key": key })).await {
                Ok(v) => ollama_models(&v),
                Err(_) => Err("Couldn't reach Ollama. Is it open on this computer?".into()),
            };
            with(|s| {
                s.ollama = Some(r);
                s.ollama_loading = false;
            });
        });
        cx.notify();
    }

    fn ollama_pull(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input = pull_input(window, cx);
        let model = input.read(cx).value().trim().to_string();
        if model.is_empty() || with(|s| s.ollama_pulling) {
            return;
        }
        let base = self.cm_base_url.read(cx).value().trim().to_string();
        let key = self.cm_api_key.read(cx).value().trim().to_string();
        with(|s| {
            s.ollama_pulling = true;
            s.ollama_progress = "Starting pull…".into();
        });
        let (done_tx, done_rx) = async_channel::bounded::<bool>(1);
        self.extras_run(cx, move |api, ping| async move {
            let body = json!({ "model": model, "base_url": base, "api_key": key });
            let mut ok = true;
            match api.open_post_stream("/api/ollama/pull", body).await {
                Ok(mut stream) => {
                    while let Some(rec) = stream.next_event().await {
                        ok = rec.get("error").is_none();
                        with(|s| s.ollama_progress = pull_progress(&rec));
                        let _ = ping.send(()).await;
                    }
                }
                Err(e) => {
                    ok = false;
                    with(|s| s.ollama_progress = format!("Failed: {}", api_error_text(&e)));
                }
            }
            with(|s| s.ollama_pulling = false);
            let _ = done_tx.send(ok).await;
        });
        // A finished pull clears the box and shows the new model in the list.
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(true) = done_rx.recv().await {
                let _ = this.update_in(cx, |root, window, cx| {
                    input.update(cx, |s, cx| s.set_value("", window, cx));
                    with(|s| s.ollama_progress.clear());
                    root.ollama_load(cx);
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn pick_model(&mut self, id: String, name: String, names: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let cur_name = self.cm_name.read(cx).value().trim().to_string();
        let cur_id = self.cm_model_id.read(cx).value().trim().to_string();
        // Only replace a display name that was blank or filled in by an earlier pick.
        if cur_name.is_empty() || cur_name == cur_id || names.contains(&cur_name) {
            self.cm_name.update(cx, |s, cx| s.set_value(name, window, cx));
        }
        self.cm_model_id.update(cx, |s, cx| s.set_value(id, window, cx));
        cx.notify();
    }

    /// Under the Add a model fields: models to pick for the chosen credential.
    pub(super) fn model_suggestions(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let cred = self.cm_credential.read(cx).value().trim().to_string();
        let typed = self.cm_model_id.read(cx).value().to_string();
        if cred != "ollama" {
            with(|s| {
                s.ollama = None;
                s.ollama_progress.clear();
            });
        }
        let mut col = div().flex().flex_col().gap(px(8.)).w_full();
        let mut any = false;

        if self.catalog.iter().any(|pv| s(pv, "id") == cred) {
            let have = with(|s| s.catalog_models.as_ref().map(|(c, m)| (c == &cred).then(|| m.clone())));
            match have {
                Some(Some(models)) => {
                    let names: Vec<String> = models.iter().filter_map(|m| m.get("name").and_then(Value::as_str)).map(str::to_string).collect();
                    let picks = catalog_matches(&models, &typed, 8);
                    if !picks.is_empty() && !picks.iter().any(|(id, _)| *id == typed.trim()) {
                        any = true;
                        let mut row = div().flex().flex_row().flex_wrap().gap(px(6.));
                        for (id, name) in picks {
                            let names = names.clone();
                            let label = if name == id { id.clone() } else { format!("{name} · {id}") };
                            row = row.child(widgets::button(format!("cm_pick_{id}"), label, BtnKind::Secondary, &p, false, cx, move |this, window, cx| {
                                this.pick_model(id.clone(), name.clone(), names.clone(), window, cx)
                            }));
                        }
                        col = col.child(muted(&p, "Pick a model:")).child(row);
                    }
                }
                _ => {
                    with(|s| s.catalog_models = Some((cred.clone(), Vec::new())));
                    let c = cred.clone();
                    self.extras_run(cx, move |api, _ping| async move {
                        let r = api.get(&format!("/api/providers/catalog/{}", crate::api::urlencode(&c))).await;
                        let models = r.ok().and_then(|v| v.get("models").and_then(Value::as_array).cloned()).unwrap_or_default();
                        with(|s| s.catalog_models = Some((c, models)));
                    });
                }
            }
        }

        if cred == "ollama" {
            any = true;
            let (list, loading, pulling, progress) = with(|s| (s.ollama.clone(), s.ollama_loading, s.ollama_pulling, s.ollama_progress.clone()));
            if list.is_none() && !loading {
                self.ollama_load(cx);
            }
            let line = match (&list, loading) {
                (_, true) => "Detecting installed models…".to_string(),
                (None, _) => "Models show up here when Ollama is open on this computer.".to_string(),
                (Some(Err(e)), _) => format!("{e} Make sure Ollama is installed and open on this computer."),
                (Some(Ok(m)), _) if m.is_empty() => "No models found.".to_string(),
                (Some(Ok(m)), _) => format!("{} model{} installed. Click one to use it:", m.len(), if m.len() == 1 { "" } else { "s" }),
            };
            let mut box_ = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .w_full()
                .p(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(div().flex_1().min_w(px(0.)).child(muted(&p, line)))
                        .child(widgets::button("ollama_refresh", if loading { "Loading…" } else { "Refresh" }, BtnKind::Secondary, &p, loading, cx, |this, _w, cx| {
                            this.ollama_load(cx)
                        })),
                );
            if let Some(Ok(models)) = &list {
                let mut row = div().flex().flex_row().flex_wrap().gap(px(6.));
                for id in models.clone() {
                    let kind = if typed.trim() == id { BtnKind::Primary } else { BtnKind::Secondary };
                    row = row.child(widgets::button(format!("ollama_pick_{id}"), id.clone(), kind, &p, false, cx, move |this, window, cx| {
                        this.pick_model(id.clone(), id.clone(), Vec::new(), window, cx)
                    }));
                }
                box_ = box_.child(row);
            }
            let input = pull_input(window, cx);
            let empty = input.read(cx).value().trim().is_empty();
            box_ = box_.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().min_w(px(0.)).child(widgets::input_box(&p, &input)))
                    .child(widgets::button("ollama_pull", if pulling { "Pulling…" } else { "Pull" }, BtnKind::Secondary, &p, pulling || empty, cx, |this, window, cx| {
                        this.ollama_pull(window, cx)
                    })),
            );
            if !progress.is_empty() {
                box_ = box_.child(div().font_family("Consolas").text_size(px(11.)).text_color(p.ink_muted).child(progress));
            }
            col = col.child(box_);
        }
        any.then(|| col.into_any_element())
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
            controls.extend(confirm_action_button("lessons_delete".into(), "lessons_delete".into(), "Delete", "Yes, delete what it learned", &p, cx, |this, _w, cx| {
                this.lessons_clear(cx)
            }));
        }
        let hint = error.unwrap_or_else(|| lessons_hint(count));
        Some(self.setting_row("What zWork learned", &hint, div().flex().flex_row().gap(px(6.)).children(controls).into_any_element()))
    }

    // -- Help: send logs -------------------------------------------------------

    fn logs_send(&self, cx: &mut Context<Self>) {
        with(|s| {
            s.logs_sending = true;
            s.logs_code = None;
            s.logs_error = None;
        });
        self.extras_run(cx, |api, _ping| async move {
            let r = api.post("/api/logs/send", json!({})).await;
            with(|s| {
                s.logs_sending = false;
                match r.as_ref().ok().map(|v| str_of(v, "code")).filter(|c| !c.is_empty()) {
                    Some(code) => s.logs_code = Some(code),
                    None => s.logs_error = Some(r.err().map(|e| api_error_text(&e)).unwrap_or_else(|| "Couldn't send the logs. Try again.".into())),
                }
            });
        });
        cx.notify();
    }

    fn logs_open(&self, cx: &mut Context<Self>) {
        with(|s| s.logs_error = None);
        self.extras_run(cx, |api, _ping| async move {
            if let Err(e) = api.post("/api/logs/open", json!({})).await {
                with(|s| s.logs_error = Some(api_error_text(&e)));
            }
        });
    }

    /// Help: "Send logs" with "Open log folder". Sending asks first, like React.
    pub(super) fn logs_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (sending, code, error) = with(|s| (s.logs_sending, s.logs_code.clone(), s.logs_error.clone()));
        let asking = ui_expanded("logs_send");
        let controls: Vec<AnyElement> = if asking {
            vec![
                widgets::button("logs_send_yes", "Send", BtnKind::Primary, &p, false, cx, |this, _w, cx| {
                    ui_set_expanded("logs_send", false);
                    this.logs_send(cx)
                }),
                widgets::button("logs_send_no", "Cancel", BtnKind::Ghost, &p, false, cx, |_this, _w, cx| {
                    ui_set_expanded("logs_send", false);
                    cx.notify()
                }),
            ]
        } else {
            vec![
                widgets::button("logs_open", "Open log folder", BtnKind::Secondary, &p, false, cx, |this, _w, cx| this.logs_open(cx)),
                widgets::button("logs_send", if sending { "Sending" } else { "Send logs" }, BtnKind::Primary, &p, sending, cx, |_this, _w, cx| {
                    ui_set_expanded("logs_send", true);
                    cx.notify()
                }),
            ]
        };
        let desc = if asking {
            "Only zWork's error logs go to the zWork team. Your messages, replies, files and keys are left out."
        } else {
            "Something not working? Send the team a report of what went wrong. You get a code to give whoever is helping you."
        };
        let mut col = div()
            .flex()
            .flex_col()
            .w_full()
            .child(self.setting_row("Send logs", desc, div().flex().flex_row().gap(px(6.)).children(controls).into_any_element()));
        if let Some(code) = code {
            col = col.child(
                div()
                    .pb(px(12.))
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .child(format!("Sent. Your code is {code}. Send it to whoever is helping you.")),
            );
        }
        if let Some(e) = error {
            col = col.child(div().pb(px(12.)).child(error_line(&p, e)));
        }
        col.into_any_element()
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

/// What zWork found, in plain words: the backend's own text names commands and settings files.
fn ai_app_detail(id: &str, found: bool, reuse: bool) -> &'static str {
    match (id, found, reuse) {
        (_, _, true) => "Found on this computer, with settings zWork can use.",
        ("claude_code", true, false) => "It's on this computer, but zWork found no saved settings it can use.",
        (_, true, false) => "Found on this computer.",
        _ => "Not found on this computer.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn ai_apps_are_described_in_plain_words() {
        for id in ["claude_code", "ollama", "codex", "github_copilot", "mlx"] {
            for (found, reuse) in [(true, true), (true, false), (false, false)] {
                let text = ai_app_detail(id, found, reuse);
                assert!(!text.contains("CLI") && !text.contains('/'), "{text}");
            }
        }
        assert_eq!(ai_app_detail("ollama", false, false), "Not found on this computer.");
    }

    #[test]
    fn pull_progress_reads_like_the_web_app() {
        assert_eq!(pull_progress(&json!({ "status": "success" })), "Done");
        assert_eq!(pull_progress(&json!({ "status": "downloading", "total": 200, "completed": 50 })), "downloading 25%");
        assert_eq!(pull_progress(&json!({ "status": "downloading", "total": 0, "completed": 0 })), "downloading 0%");
        assert_eq!(pull_progress(&json!({ "status": "pulling manifest" })), "pulling manifest");
        assert_eq!(pull_progress(&json!({ "error": "model not found" })), "Failed: model not found");
    }

    #[test]
    fn ollama_models_or_its_error() {
        assert_eq!(ollama_models(&json!({ "models": [{ "id": "llama3.2", "name": "llama3.2" }, { "name": "no id" }] })), Ok(vec!["llama3.2".to_string()]));
        assert_eq!(ollama_models(&json!({ "models": [], "error": "Ollama isn't running" })), Err("Ollama isn't running".to_string()));
        assert_eq!(ollama_models(&json!({ "models": [], "error": "" })), Ok(vec![]));
    }

    #[test]
    fn catalog_matches_filter_by_id_or_name() {
        let models = vec![json!({ "id": "gpt-5", "name": "GPT-5" }), json!({ "id": "o3-mini", "name": "" }), json!({ "name": "no id" })];
        assert_eq!(catalog_matches(&models, "", 8).len(), 2);
        assert_eq!(catalog_matches(&models, "gpt", 8), vec![("gpt-5".to_string(), "GPT-5".to_string())]);
        assert_eq!(catalog_matches(&models, " O3 ", 8), vec![("o3-mini".to_string(), "o3-mini".to_string())]);
        assert_eq!(catalog_matches(&models, "", 1).len(), 1);
    }

    #[test]
    fn chatgpt_copy_per_state() {
        assert!(chatgpt_copy("connected", "a@b.c").1.starts_with("Signed in as a@b.c. Pick"));
        assert!(chatgpt_copy("connected", "").1.starts_with("Pick"));
        assert!(chatgpt_copy("signing_in", "").0.is_none());
        assert_eq!(chatgpt_copy("plan_off", "").0.map(|b| b.0), Some("Permission needed"));
        assert_eq!(chatgpt_copy("anything", "").0.map(|b| b.0), Some("Signed out"));
    }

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
