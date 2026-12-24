//! Models: which AI answers you, plans you already pay for, and your own keys.

use super::connectors::{error_line, muted};
use super::extras::{str_of, with};
use super::*;
use crate::app::{api_error_text, AppEvent};

#[derive(Default)]
struct SettingsUi {
    catalog_input: Option<Entity<InputState>>,
    catalog_selected: Option<String>,
}

thread_local! {
    static SETTINGS_UI: RefCell<SettingsUi> = RefCell::new(SettingsUi::default());
}

fn catalog_search_input(window: &mut Window, cx: &mut Context<Root>) -> Entity<InputState> {
    let existing = SETTINGS_UI.with(|u| u.borrow().catalog_input.clone());
    if let Some(e) = existing {
        return e;
    }
    let entity = cx.new(|cx| InputState::new(window, cx).placeholder("Search providers, e.g. openai, groq, ollama"));
    cx.observe(&entity, |_this, _e, cx| cx.notify()).detach();
    SETTINGS_UI.with(|u| u.borrow_mut().catalog_input = Some(entity.clone()));
    entity
}

fn catalog_selected() -> Option<String> {
    SETTINGS_UI.with(|u| u.borrow().catalog_selected.clone())
}

fn set_catalog_selected(v: Option<String>) {
    SETTINGS_UI.with(|u| u.borrow_mut().catalog_selected = v);
}

/// Label + optional hint + input box, for forms inside cards.
fn form_field(p: &Palette, label: &str, hint: Option<&str>, input: &Entity<InputState>, width_class: f32) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .flex_1()
        .min_w(px(width_class))
        .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(label.to_string()))
        .when_some(hint, |d, h| {
            d.child(div().text_size(px(11.5)).line_height(px(17.)).text_color(p.ink_muted).child(h.to_string()))
        })
        .child(widgets::input_box(p, input))
        .into_any_element()
}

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

/// What zWork found, in plain words: the backend's own text names commands and settings files.
fn ai_app_detail(id: &str, found: bool, reuse: bool) -> &'static str {
    match (id, found, reuse) {
        (_, _, true) => "Found on this computer, with settings zWork can use.",
        ("claude_code", true, false) => "It's on this computer, but zWork found no saved settings it can use.",
        (_, true, false) => "Found on this computer.",
        _ => "Not found on this computer.",
    }
}

impl Root {
    fn catalog_detail(&self, pv: &Value, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
        let id = s(pv, "id");
        let name = pv.get("name").and_then(Value::as_str).filter(|v| !v.is_empty()).unwrap_or(&id).to_string();
        let configured = pv.get("configured").and_then(Value::as_bool).unwrap_or(false);
        let keyless = pv.get("keyless").and_then(Value::as_bool).unwrap_or(false);
        let api = s(pv, "api");
        let base_url = s(pv, "base_url");
        let doc = s(pv, "doc");
        let env = match pv.get("env") {
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            Some(Value::String(st)) => st.clone(),
            _ => String::new(),
        };
        let models = pv.get("model_count").and_then(Value::as_u64).unwrap_or(0);

        let mut details = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line_strong)
            .bg(p.paper);
        details = details.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .w_full()
                .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(name.clone()))
                .child(div().font_family("Consolas").text_size(px(10.5)).text_color(p.ink_faint).child(id.clone()))
                .when(configured, |d| d.child(badge(p, "Configured", Tone::Success)))
                .when(keyless, |d| d.child(badge(p, "No key needed", Tone::Info))),
        );
        if !api.is_empty() {
            details = details.child(self.value_row("API style", &api, false));
        }
        if !base_url.is_empty() {
            details = details.child(self.value_row("Base URL", &base_url, true));
        }
        if !env.is_empty() {
            details = details.child(self.value_row("Env var", &env, true));
        }
        if models > 0 {
            details = details.child(self.value_row("Models", &format!("{models} in catalog"), false));
        }

        let cred = id.clone();
        let base = base_url.clone();
        let name_toast = name.clone();
        let doc_url = doc.clone();
        let mut actions = div().flex().flex_row().flex_wrap().items_center().gap(px(8.)).pt(px(2.)).child(widgets::button(
            format!("catalog_use_{id}"),
            "Use in model form",
            BtnKind::Primary,
            p,
            false,
            cx,
            move |this, window, cx| {
                this.cm_credential.update(cx, |state, cx| state.set_value(cred.clone(), window, cx));
                this.cm_base_url.update(cx, |state, cx| state.set_value(base.clone(), window, cx));
                this.toast(format!("Using {}. Paste its API key in Add a model.", name_toast));
                cx.notify();
            },
        ));
        if !doc_url.is_empty() {
            actions = actions.child(widgets::button(
                format!("catalog_docs_{id}"),
                "Provider docs",
                BtnKind::Secondary,
                p,
                false,
                cx,
                move |_this, _w, _cx| {
                    let _ = open_url(&doc_url);
                },
            ));
        }
        let close_id = id.clone();
        actions = actions.child(widgets::button(
            format!("catalog_close_{id}"),
            "Close",
            BtnKind::Ghost,
            p,
            false,
            cx,
            move |_this, _w, cx| {
                let cur = catalog_selected();
                if cur.as_deref() == Some(close_id.as_str()) {
                    set_catalog_selected(None);
                }
                cx.notify();
            },
        ));
        details = details.child(actions);
        details.into_any_element()
    }

    pub(super) fn settings_models(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let models = self.models();

        // -- Direct connections (Claude Code / Codex / OpenCode) --------------
        let direct = self.providers.get("direct").cloned().unwrap_or(Value::Null);
        let direct_rows: [(&str, &str, &str, &str); 3] = [
            ("claude", "claude", "Claude Code", "claude auth login"),
            ("codex", "openai", "Codex", "codex login"),
            ("opencode", "opencode", "OpenCode", "opencode auth login"),
        ];
        let mut direct_card = settings_card(&p).py(px(4.));
        for (idx, (key, brand, title, cmd)) in direct_rows.into_iter().enumerate() {
            let info = direct.get(key).cloned().unwrap_or(Value::Null);
            let connected = info.get("connected").and_then(Value::as_bool).unwrap_or(false);
            let installed = info.get("installed").and_then(Value::as_bool).unwrap_or(false);
            let models_n = info.get("models").and_then(Value::as_u64).unwrap_or(0);
            let sub = if connected {
                match key {
                    "claude" => "Your Claude Code sign-in. Pick Claude Code in the model menu.".to_string(),
                    "codex" => "Your ChatGPT sign-in through Codex. Pick Codex in the model menu.".to_string(),
                    _ => format!(
                        "{} models from your OpenCode sign-in are in the model menu.",
                        models_n
                    ),
                }
            } else if installed {
                format!("Installed, but not signed in. Run {} in a terminal, then reopen Settings.", cmd)
            } else {
                format!("Not found. Install it and run {} in a terminal.", cmd)
            };
            direct_card = direct_card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .px(px(12.))
                    .py(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(36.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.paper)
                            .child(widgets::provider_icon(brand, &p, 18.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(p.ink_muted)
                                    .whitespace_normal()
                                    .child(sub),
                            ),
                    )
                    .child(badge(
                        &p,
                        if connected { "Connected" } else { "Not connected" },
                        if connected { Tone::Success } else { Tone::Neutral },
                    )),
            );
            if idx < direct_rows.len() - 1 {
                direct_card = direct_card.child(divider(&p));
            }
        }

        // -- Available models ------------------------------------------------
        let mut default_list = settings_card(&p).gap(px(2.)).py(px(8.));
        if models.is_empty() {
            default_list = default_list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(8.))
                    .child(widgets::icon(IconName::CircleAlert, p.ink_faint, 15.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(p.ink_muted)
                            .child("No models yet. Paste a provider API key below, or add a custom model."),
                    ),
            );
        }
        let mut model_rows = div().flex().flex_col().gap(px(2.)).w_full();
        for (i, m) in models.iter().enumerate() {
            let id = m.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = m.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
            let subtitle = m.get("subtitle").and_then(Value::as_str).unwrap_or("").to_string();
            let selected = id == self.model;
            let choose = id.clone();
            let base = if selected { p.paper.blend(p.overlay_selected) } else { alpha(p.paper, 0.0) };
            let hover = if selected { p.paper.blend(p.overlay_selected) } else { p.paper.blend(p.overlay_hover) };
            let row = hover_bg(format!("set_model_{i}"), base, hover, cx, move |el, cx| {
                el.flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if selected { p.line_strong } else { alpha(p.line, 0.0) })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.set_default_model(&choose, cx);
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
                                    .text_size(px(13.))
                                    .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                    .text_color(p.ink)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(name.clone()),
                            )
                            .when(!subtitle.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(p.ink_faint)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(subtitle.clone()),
                                )
                            }),
                    )
                    .when(selected, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.))
                                .flex_none()
                                .child(widgets::icon(IconName::Check, p.ink, 14.))
                                .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink_soft).child("Default")),
                        )
                    })
                    .when(!selected, |d| {
                        d.child(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child("Use"))
                    })
            });
            model_rows = model_rows.child(row);
        }
        default_list = default_list.child(model_rows);

        // -- Provider API keys ----------------------------------------------
        let provider_row = |cred: &'static str, label: &str, key_input: Entity<InputState>, cx: &mut Context<Root>| -> AnyElement {
            let configured = self
                .providers
                .get("credentials")
                .and_then(|c| c.get(cred))
                .and_then(|c| c.get("configured"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let input = widgets::input_box(&p, &key_input);
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .w_full()
                .py(px(14.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .w_full()
                        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(label.to_string()))
                        .child(div().font_family("Consolas").text_size(px(10.5)).text_color(p.ink_faint).child(cred))
                        .child(div().flex_1())
                        .child(badge(&p, if configured { "Configured" } else { "Not set" }, if configured { Tone::Success } else { Tone::Neutral })),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .w_full()
                        .child(div().flex_1().min_w(px(0.)).child(input))
                        .child(widgets::button(
                            format!("save_key_{cred}"),
                            "Save key",
                            BtnKind::Secondary,
                            &p,
                            false,
                            cx,
                            move |this, window, cx| {
                                let ent = match cred {
                                    "anthropic" => this.key_anthropic.clone(),
                                    "zwork_router" => this.key_router.clone(),
                                    _ => this.key_openai.clone(),
                                };
                                this.save_provider_key(cred, ent, window, cx);
                            },
                        )),
                )
                .into_any_element()
        };

        let keys_card = settings_card(&p)
            .child(provider_row("openai", "OpenAI", self.key_openai.clone(), cx))
            .child(divider(&p))
            .child(provider_row("anthropic", "Anthropic", self.key_anthropic.clone(), cx))
            .child(divider(&p))
            .child(provider_row("zwork_router", "zWork Router", self.key_router.clone(), cx));

        // -- Provider catalog (searchable) ----------------------------------
        let catalog_input = catalog_search_input(window, cx);
        let query = catalog_input.read(cx).value().trim().to_lowercase();
        let popular = [
            "anthropic", "openai", "google", "openrouter", "deepseek", "xai", "mistral", "groq", "zai", "ollama",
        ];
        let mut providers: Vec<&Value> = self
            .catalog
            .iter()
            .filter(|pv| {
                if query.is_empty() {
                    return true;
                }
                let id = s(pv, "id").to_lowercase();
                let name = pv.get("name").and_then(Value::as_str).unwrap_or("").to_lowercase();
                id.contains(&query) || name.contains(&query)
            })
            .collect();
        providers.sort_by_key(|pv| {
            let id = s(pv, "id");
            let configured = pv.get("configured").and_then(Value::as_bool).unwrap_or(false);
            let rank = popular
                .iter()
                .position(|x| *x == id.as_str())
                .unwrap_or(usize::MAX / 2);
            (if configured { 0usize } else { 1usize }, rank, id.to_lowercase())
        });
        let total_matched = providers.len();
        let limit = if query.is_empty() { 24 } else { 40 };
        let shown: Vec<&Value> = providers.into_iter().take(limit).collect();

        let mut catalog_card = settings_card(&p)
            .py(px(14.))
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .child(div().flex_1().min_w(px(0.)).child(widgets::input_box(&p, &catalog_input)))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.5))
                            .text_color(p.ink_faint)
                            .child(if self.catalog.is_empty() {
                                if self.catalog_loaded { "No providers found".to_string() } else { "Loading…".to_string() }
                            } else {
                                format!("{total_matched} of {}", self.catalog.len())
                            }),
                    ),
            );

        let selected = catalog_selected();
        if let Some(sel_id) = &selected {
            if let Some(pv) = self.catalog.iter().find(|pv| s(pv, "id") == *sel_id) {
                catalog_card = catalog_card.child(self.catalog_detail(pv, &p, cx));
            }
        }

        if !shown.is_empty() {
            let mut list = div().flex().flex_col().gap(px(2.)).w_full();
            for pv in &shown {
                let id = s(pv, "id");
                let name = pv.get("name").and_then(Value::as_str).filter(|v| !v.is_empty()).unwrap_or(&id).to_string();
                let configured = pv.get("configured").and_then(Value::as_bool).unwrap_or(false);
                let keyless = pv.get("keyless").and_then(Value::as_bool).unwrap_or(false);
                let supported = pv.get("supported").and_then(Value::as_bool).unwrap_or(true);
                let model_count = pv.get("model_count").and_then(Value::as_u64).unwrap_or(0);
                let is_sel = selected.as_deref() == Some(id.as_str());
                let base = if is_sel { p.paper.blend(p.overlay_selected) } else { alpha(p.paper, 0.0) };
                let hover = if is_sel { p.paper.blend(p.overlay_selected) } else { p.paper.blend(p.overlay_hover) };
                let toggle_id = id.clone();
                let row_key = id.clone();
                let row = hover_bg(format!("catalog_row_{row_key}"), base, hover, cx, move |el, cx| {
                    el.flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .w_full()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(10.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                            let cur = catalog_selected();
                            let next = if cur.as_deref() == Some(toggle_id.as_str()) {
                                None
                            } else {
                                Some(toggle_id.clone())
                            };
                            set_catalog_selected(next);
                            cx.notify();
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
                                        .text_size(px(12.5))
                                        .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(p.ink)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .font_family("Consolas")
                                        .text_size(px(10.5))
                                        .text_color(p.ink_faint)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(id.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(62.))
                                .text_size(px(11.))
                                .text_color(p.ink_faint)
                                .child(if model_count > 0 { format!("{model_count} models") } else { String::new() }),
                        )
                        .when(configured, |d| d.child(badge(&p, "Configured", Tone::Success)))
                        .when(keyless && !configured, |d| d.child(badge(&p, "No key", Tone::Info)))
                        .when(!supported, |d| d.child(badge(&p, "Not supported", Tone::Neutral)))
                        .child(widgets::icon(if is_sel { IconName::ChevronDown } else { IconName::ChevronRight }, p.ink_faint, 14.))
                });
                list = list.child(row);
            }
            catalog_card = catalog_card.child(list);
            if total_matched > shown.len() {
                catalog_card = catalog_card.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.ink_faint)
                        .child(format!(
                            "Showing {} of {} providers. Search to narrow the list.",
                            shown.len(),
                            total_matched
                        )),
                );
            }
        } else if self.catalog_loaded && !self.catalog.is_empty() {
            let ci = catalog_input.clone();
            catalog_card = catalog_card.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .w_full()
                    .py(px(6.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(p.ink_muted)
                            .child(format!("No providers match “{}”.", catalog_input.read(cx).value().trim())),
                    )
                    .child(widgets::button("catalog_clear", "Clear search", BtnKind::Secondary, &p, false, cx, move |_this, window, cx| {
                        ci.update(cx, |state, cx| state.set_value("", window, cx));
                        cx.notify();
                    })),
            );
        }

        // -- Your models ------------------------------------------------------
        let custom = self.settings.get("custom_models").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut custom_card = settings_card(&p).py(px(2.));
        if custom.is_empty() {
            custom_card = custom_card.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(p.ink_muted)
                    .child("No custom models yet. Add one below to point zWork at any OpenAI- or Anthropic-compatible endpoint."),
            );
        }
        for cm in &custom {
            let id = s(cm, "id");
            let name = s(cm, "name");
            let cred = s(cm, "credential");
            let model_id = s(cm, "model_id");
            let del_id = id.clone();
            let controls = ask_button(format!("del_custom_{id}"), "Remove", Confirm {
                title: format!("Remove {}?", quoted(&name)).into(),
                body: "zWork forgets this model and its address.".into(),
                keep: "Keep model".into(),
                confirm: "Remove model".into(),
                action: act(move |this, _, cx| this.delete_custom_model(&del_id, cx)),
            }, &p, cx);
            custom_card = custom_card.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .py(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(180.))
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(if name.is_empty() { model_id.clone() } else { name }),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(10.5))
                                    .text_color(p.ink_faint)
                                    .child(format!("{cred} · {model_id}")),
                            ),
                    )
                    .child(div().flex().flex_row().items_center().gap(px(6.)).child(controls)),
            );
        }

        let chatgpt = self.chatgpt_card(cx);
        let ai_apps = self.ai_apps_card(cx);

        // -- Add a model ------------------------------------------------------
        let selected_provider = catalog_selected().and_then(|id| {
            self.catalog
                .iter()
                .find(|pv| s(pv, "id") == id)
                .map(|pv| (id, pv.get("name").and_then(Value::as_str).unwrap_or("").to_string()))
        });
        let mut add_card = settings_card(&p).py(px(14.)).gap(px(12.));
        if let Some((sel_id, sel_name)) = &selected_provider {
            let sel_short = if sel_name.is_empty() { sel_id.clone() } else { sel_name.clone() };
            add_card = add_card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.line_strong)
                    .bg(p.paper)
                    .child(widgets::icon(IconName::Sparkles, p.ink_muted, 14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(p.ink_soft)
                            .child(format!(
                                "Prefilled for {sel_short} ({sel_id}). Paste your API key below — it is saved under that credential id."
                            )),
                    ),
            );
        }
        add_card = add_card
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(10.))
                    .w_full()
                    .child(form_field(&p, "Display name", None, &self.cm_name, 200.))
                    .child(form_field(&p, "Model ID", None, &self.cm_model_id, 200.)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(10.))
                    .w_full()
                    .child(form_field(&p, "Credential id", None, &self.cm_credential, 200.))
                    .child(form_field(&p, "Base URL", Some("Optional. Leave empty for the provider default."), &self.cm_base_url, 200.)),
            )
            .child(form_field(&p, "API key", Some("Optional. Saved for this credential id on this computer."), &self.cm_api_key, 200.))
            .children(self.model_suggestions(window, cx))
            .child(divider(&p))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .text_size(px(11.))
                            .text_color(p.ink_faint)
                            .child("Credential id examples: openai, anthropic, openrouter, ollama"),
                    )
                    .child(widgets::button(
                        "add_custom_model",
                        "Add model",
                        BtnKind::Primary,
                        &p,
                        self.settings_busy,
                        cx,
                        |this, window, cx| this.add_custom_model(window, cx),
                    )),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Models",
                "Choose the model zWork uses and connect your own provider keys.",
            ))
            .children(chatgpt)
            .child(group(
                &p,
                "Accounts on this computer",
                Some("zWork can use AI accounts you already have here, so you don't need a separate key. To connect Gmail, Slack, Drive and others, use Connectors in Settings."),
                ai_apps,
            ))
            .child(group(
                &p,
                "Direct connections",
                Some("Use the Claude, ChatGPT and OpenCode plans you already signed in to on this computer. They appear in the model menu with their own icon."),
                direct_card,
            ))
            .child(group(
                &p,
                "Available models",
                Some("Click a model to make it the default for new chats."),
                default_list,
            ))
            .child(group(
                &p,
                "Provider API keys",
                Some("Keys are stored on this computer by the local engine and only sent to the provider you use."),
                keys_card,
            ))
            .child(group(
                &p,
                "Provider catalog",
                Some("Every provider zWork can talk to. Pick one to prefill the model form below — the API key you paste there is saved under its credential id."),
                catalog_card,
            ))
            .child(group(
                &p,
                "Your models",
                Some("Custom endpoints you added yourself. Remove one when you no longer use it."),
                custom_card,
            ))
            .child(group(
                &p,
                "Add a model",
                Some("Point zWork at any OpenAI- or Anthropic-compatible endpoint. The API key is saved under the credential id."),
                add_card,
            ))
            .into_any_element()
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
            actions.push(ask_button("chatgpt_disconnect", "Disconnect", Confirm {
                title: "Disconnect ChatGPT?".into(),
                body: "zWork stops using your ChatGPT subscription. You can connect it again any time.".into(),
                keep: "Keep connected".into(),
                confirm: "Disconnect".into(),
                action: act(|this, _, cx| {
                    this.chatgpt_action(false, cx)
                }),
            }, &p, cx));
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
}
