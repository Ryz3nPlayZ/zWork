//! Privacy.

use super::*;

impl Root {
    pub(super) fn settings_privacy(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let bool_setting = |key: &str, default: bool| -> bool { self.settings.get(key).and_then(Value::as_bool).unwrap_or(default) };
        let data_card = settings_card(&p)
                    .child(self.settings_toggle_row(
                        "set_telemetry",
                        "Share anonymous usage stats",
                        "Counts like how often zWork is opened and which features get used, so we know what to improve. Never your messages, replies, file names, keys, or screenshots.",
                        "telemetry_enabled",
                        bool_setting("telemetry_enabled", true),
                        cx,
                    ))
                    .child(divider(&p))
                    .child(self.settings_toggle_row(
                        "set_error_reports",
                        "Send error reports",
                        "When something breaks, like a model that stops answering, zWork tells us what went wrong so we can fix it. Never your messages, file names, or keys.",
                        "error_reports_enabled",
                        bool_setting("error_reports_enabled", true),
                        cx,
                    ))
                    .child(divider(&p))
                    .child(self.settings_toggle_row(
                        "set_privacy_mask",
                        "Hide keys and card numbers from AI models",
                        "Before a message leaves this computer, zWork swaps API keys, access tokens, card numbers and social security numbers for stand-ins like [[card-1]], then puts the real ones back in the reply.",
                        "privacy_mask",
                        bool_setting("privacy_mask", true),
                        cx,
                    ))
                    .child(divider(&p))
                    .child(self.settings_toggle_row(
                        "set_learn",
                        "Learn from chats that went well",
                        "Save short notes of what worked and reuse them on similar requests. Off by default.",
                        "learn_from_runs",
                        bool_setting("learn_from_runs", false),
                        cx,
                    ))
                    .when_some(self.lessons_row(bool_setting("learn_from_runs", false), cx), |d, row| d.child(divider(&p)).child(row))
                    .child(divider(&p))
                    .child(self.settings_toggle_row(
                        "set_memory",
                        "Memory",
                        "Let zWork remember facts and preferences you share.",
                        "memory_enabled",
                        bool_setting("memory_enabled", true),
                        cx,
                    ))
                    .child(divider(&p))
                    .child(self.setting_row(
                        "Your content is never collected",
                        "What you type, what zWork writes back, and your files are never sent to us. This can't be turned off.",
                        badge(&p, "Always", Tone::Success),
                    ));
        let policies_card = settings_card(&p)
            .child(self.setting_row(
                "Privacy Policy",
                "What zWork collects and what it never does.",
                widgets::button("privacy_open_policy", "Open", BtnKind::Secondary, &p, false, cx, |_this, _w, _cx| {
                    let _ = open_url("https://tryzwork.app/privacy");
                }),
            ))
            .child(divider(&p))
            .child(self.setting_row(
                "Terms of Service",
                "The rules for using zWork.",
                widgets::button("privacy_open_terms", "Open", BtnKind::Secondary, &p, false, cx, |_this, _w, _cx| {
                    let _ = open_url("https://tryzwork.app/terms");
                }),
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Privacy",
                "Your chats and files stay on this computer. They only go to the AI model you picked, to get an answer.",
            ))
            .child(group(&p, "Your data", None, data_card))
            .child(group(&p, "Policies", None, policies_card))
            .into_any_element()
    }
}
