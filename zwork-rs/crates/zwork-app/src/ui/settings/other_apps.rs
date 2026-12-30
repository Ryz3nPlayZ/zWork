//! Models: AI apps already on this computer that can answer chats (OpenCode,
//! Claude Code, Codex). Each uses its own account and starts switched off.
//! Settings and the "Connect your model" window show the same card.

use super::extras::{str_of, with};
use super::*;
use crate::app::{api_error_text, AppEvent};
use crate::ui::page::{self, Kind};

fn flag(app: &Value, key: &str) -> bool {
    app.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// What the switch means, in the person's words.
pub(crate) fn app_copy(app: &Value) -> String {
    let name = str_of(app, "name");
    if flag(app, "on") && !flag(app, "installed") {
        return format!("zWork can't find {name} on this computer any more. Install it again, or switch this off.");
    }
    let limits = if flag(app, "has_models") {
        "It asks before changing your own files."
    } else {
        "With Full access it can change files. Otherwise it can only read them."
    };
    format!("Let the {name} on this computer answer your chats. It uses its own account, which zWork never sees, and none of your zWork allowance. {limits}")
}

/// (id, label) for each model the app offers, "same as in the app" first. The
/// saved one stays in the list when the app no longer has it.
pub(crate) fn model_choices(app: &Value, models: &[Value]) -> Vec<(String, String)> {
    let saved = str_of(app, "model");
    let mut out = vec![(String::new(), format!("Same as in {}", str_of(app, "name")))];
    if !saved.is_empty() && !models.iter().any(|m| str_of(m, "id") == saved) {
        out.push((saved.clone(), saved));
    }
    out.extend(models.iter().map(|m| (str_of(m, "id"), format!("{} ({})", str_of(m, "name"), str_of(m, "from")))));
    out
}

impl Root {
    fn other_app_save(&self, id: String, patch: Value, cx: &mut Context<Self>) {
        let tx = self.tx.clone();
        with(|s| s.other_app_error = None);
        self.extras_run(cx, move |api, _ping| async move {
            if let Err(e) = api.put(&format!("/api/other-apps/{id}"), patch).await {
                with(|s| s.other_app_error = Some(format!("That wasn't saved. {}", api_error_text(&e))));
                return;
            }
            // The model menu shows what is switched on.
            let (settings, providers) = tokio::join!(api.settings(), api.providers());
            let _ = tx.send(AppEvent::SettingsUpdated { settings: settings.map_err(|e| api_error_text(&e)), providers: providers.map_err(|e| api_error_text(&e)), note: None }).await;
        });
    }

    fn other_app_models_load(&self, id: String, cx: &mut Context<Self>) {
        with(|s| s.other_app_models = Some((id.clone(), None)));
        self.extras_run(cx, move |api, _ping| async move {
            let list = api.get(&format!("/api/other-apps/{id}/models")).await.ok();
            let list = list.and_then(|v| v.get("models").and_then(Value::as_array).cloned()).unwrap_or_default();
            with(|s| s.other_app_models = Some((id, Some(list))));
        });
    }

    /// None for people who have none of these apps.
    pub(crate) fn other_apps_card(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let p = self.palette;
        let apps: Vec<Value> = self.providers.get("other_apps").and_then(Value::as_array).cloned().unwrap_or_default();
        let apps: Vec<Value> = apps.into_iter().filter(|a| flag(a, "installed") || flag(a, "on")).collect();
        if apps.is_empty() {
            return None;
        }
        let mut card = settings_card(&p);
        for (i, app) in apps.iter().enumerate() {
            let (id, name, on) = (str_of(app, "id"), str_of(app, "name"), flag(app, "on"));
            let save_id = id.clone();
            let control = widgets::toggle(SharedString::from(format!("other_app_{id}")), on, &p, cx, move |this, val, _w, cx| {
                this.other_app_save(save_id.clone(), json!({ "on": val }), cx);
            });
            card = card.when(i > 0, |c| c.child(divider(&p))).child(self.setting_row(&format!("Use {name}"), &app_copy(app), control));
            if on && flag(app, "installed") && flag(app, "has_models") {
                card = card.child(self.other_app_model_row(app, window, cx));
            }
        }
        let error = with(|s| s.other_app_error.clone());
        Some(card.when_some(error, |c, e| c.child(div().pb(px(12.)).child(super::connectors::error_line(&p, e)))))
    }

    fn other_app_model_row(&self, app: &Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (id, name, saved) = (str_of(app, "id"), str_of(app, "name"), str_of(app, "model"));
        let loaded = with(|s| s.other_app_models.clone()).filter(|(of, _)| *of == id);
        if loaded.is_none() {
            self.other_app_models_load(id.clone(), cx);
        }
        let list = loaded.and_then(|(_, list)| list);
        let choices = model_choices(app, list.as_deref().unwrap_or_default());
        let shown = choices.iter().find(|(m, _)| *m == saved).map(|(_, label)| label.clone()).unwrap_or_default();
        let items = choices
            .into_iter()
            .map(|(model, label)| {
                let id = id.clone();
                let icon = if model == saved { IconName::Check } else { IconName::Cpu };
                page::menu_item(label, icon, move |this, _w, cx| this.other_app_save(id.clone(), json!({ "model": model }), cx))
            })
            .collect();
        let hint = match &list {
            None => format!("Asking {name} which models it has…"),
            Some(l) if l.is_empty() => format!("{name} didn't list its models. You can still use the one it's set to."),
            _ => format!("Pick {name} under the message box to use it. Your connected apps, memory and scheduled jobs stay with zWork's models."),
        };
        let menu = page::button_menu(page::button(format!("other_app_model_{id}"), shown, Kind::Secondary).small(), items, &p, window, cx);
        self.setting_row(&format!("{name} model"), &hint, menu)
    }
}

#[cfg(test)]
mod tests {
    use super::{app_copy, model_choices};
    use serde_json::{json, Value};

    #[test]
    fn the_saved_model_stays_in_the_list_when_the_app_drops_it() {
        let app = json!({ "id": "opencode", "name": "OpenCode", "model": "acme/old" });
        let models = [json!({ "id": "acme/new", "name": "New", "from": "acme" })];
        let labels: Vec<String> = model_choices(&app, &models).into_iter().map(|(_, l)| l).collect();
        assert_eq!(labels, ["Same as in OpenCode", "acme/old", "New (acme)"]);
        let kept = json!({ "id": "opencode", "name": "OpenCode", "model": "acme/new" });
        assert_eq!(model_choices(&kept, &models).len(), 2, "listed once");
    }

    #[test]
    fn an_app_that_went_missing_says_so() {
        let mut app = json!({ "id": "codex", "name": "Codex", "installed": false, "on": true });
        assert!(app_copy(&app).contains("can't find Codex"));
        app["installed"] = json!(true);
        assert!(app_copy(&app).contains("can only read them"));
    }
}
