//! Account: signing in and out.

use super::*;

impl Root {
    pub(super) fn settings_account(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let name = self.account_identity().0;
        let email = self
            .user
            .as_ref()
            .and_then(|u| u.get("email").and_then(Value::as_str))
            .unwrap_or("Local mode (no cloud account)");
        let tier = self
            .user
            .as_ref()
            .and_then(|u| u.get("tier").and_then(Value::as_str))
            .unwrap_or(if self.local_mode { "local" } else { "free" });
        let signed = self.user.is_some();
        let initial: String = name.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "Z".into());
        let initials_text = self.account_identity().2;
        let avatar_file = self.avatar_file();
        let (plan_tone, plan_label) = if signed {
            (Tone::Success, format!("{} plan", tier))
        } else {
            (Tone::Neutral, format!("{} mode", tier))
        };
        let card = settings_card(&p)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .py(px(14.))
                    .child(widgets::avatar(
                        avatar_file.as_deref(),
                        if avatar_file.is_some() { &initials_text } else { &initial },
                        48.0,
                        &p,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.ink_muted)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(email.to_string()),
                            ),
                    )
                    .child(badge(&p, &plan_label, plan_tone)),
            )
            .child(divider(&p))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .py(px(6.))
                    .child(self.value_row("Name", &name, false))
                    .child(self.value_row("Email", email, false))
                    .child(self.value_row("Plan", &format!("{tier} tier"), false)),
            )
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
                    .py(px(14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(p.ink_muted)
                            .child(if signed {
                                "Signing out keeps your chats, notes and settings on this computer."
                            } else {
                                "Sign in to sync your plan and usage across computers."
                            }),
                    )
                    .child(widgets::button(
                        "account_signout",
                        if signed { "Sign out" } else { "Sign in with zWork" },
                        BtnKind::Secondary,
                        &p,
                        false,
                        cx,
                        |this, _w, cx| {
                            if this.user.is_some() {
                                this.sign_out(cx)
                            } else {
                                this.login_google(cx)
                            }
                        },
                    )),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Account",
                "Who is signed in on this computer, and which plan they're on.",
            ))
            .child(group(&p, "Your account", None, card))
            .into_any_element()
    }
}
