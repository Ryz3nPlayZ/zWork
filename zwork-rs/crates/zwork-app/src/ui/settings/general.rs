//! General settings.

use super::*;

impl Root {
    pub(super) fn settings_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let effort = self.prefs.effort.clone();
        let effort_control = segmented(
            "effort",
            &[
                ("low".to_string(), "Low", None),
                ("medium".to_string(), "Medium", None),
                ("high".to_string(), "High", None),
                ("max".to_string(), "Max", None),
            ],
            &effort,
            &p,
            cx,
            |this, v, _w, cx| {
                this.prefs.effort = v;
                this.prefs.save(&this.prefs_path);
                cx.notify();
            },
        );
        let replies_card = settings_card(&p)
            .child(self.setting_row(
                "Reasoning effort",
                "How hard the model thinks before replying. Higher is slower and costs more.",
                effort_control,
            ))
            .child(divider(&p))
            .child(self.pref_toggle_row(
                "web_search",
                "Web search by default",
                "Let replies search the web for current information.",
                "web_search",
                self.prefs.web_search,
                cx,
            ))
            .child(divider(&p))
            .child(self.pref_toggle_row(
                "plan_mode",
                "Plan before acting",
                "Ask zWork to plan first instead of changing files right away.",
                "plan_mode",
                self.prefs.plan_mode,
                cx,
            ))
            .child(divider(&p))
            .child(self.pref_toggle_row(
                "auto_approve_destructive",
                "Auto-approve destructive actions",
                "Run risky steps without asking until you close zWork. Off is safer.",
                "auto_approve_destructive",
                self.prefs.auto_approve_destructive,
                cx,
            ))
            .child(divider(&p))
            .child(self.pref_toggle_row(
                "notifications",
                "Desktop notifications",
                "Show a notification when a chat or Mote reply finishes in the background. Clicking it opens that chat.",
                "notifications",
                self.prefs.notifications,
                cx,
            ))
            .child(divider(&p))
            .child(self.pref_toggle_row(
                "show_finance",
                "Show Finance",
                "Markets, your holdings and practice trading in the sidebar. Off until you use it.",
                "show_finance",
                crate::ui::views::finance_visible(self),
                cx,
            ));
        let model_card = settings_card(&p).child(self.setting_row(
            "Default model",
            &format!("New chats start with {}. You can switch in any chat.", self.current_model_name()),
            widgets::button("general_open_models", "Change model", BtnKind::Secondary, &p, false, cx, |this, _w, cx| {
                clear_hover_state();
                this.settings_tab = SettingsTab::Models;
                cx.notify();
            }),
        ));
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(&p, "General", "How zWork thinks, chats and acts by default."))
            .child(group(&p, "Replies", None, replies_card))
            .child(group(&p, "Model", None, model_card))
            .into_any_element()
    }
}
