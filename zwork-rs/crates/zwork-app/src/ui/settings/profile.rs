//! Profile: your name, picture and what zWork should know about you.

use super::*;

impl Root {
    pub(super) fn settings_profile(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let avatar_file = self.avatar_file();
        let has_avatar = avatar_file.is_some();
        let initials_text = self.account_identity().2;
        let picture_card = settings_card(&p)
            .py(px(16.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(14.))
                    .w_full()
                    .child(widgets::avatar(
                        avatar_file.as_deref(),
                        &initials_text,
                        58.0,
                        &p,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .child("Profile picture"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .line_height(px(17.))
                                    .text_color(p.ink_muted)
                                    .child(if has_avatar {
                                        "Shown next to your name in the sidebar and settings."
                                    } else {
                                        "PNG, JPG, WebP, GIF or BMP. Without one, your initials are shown."
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_row()
                            .items_center()
                            .gap(px(7.))
                            .when(has_avatar, |d| {
                                d.child(widgets::button(
                                    "avatar_remove",
                                    "Remove",
                                    BtnKind::Secondary,
                                    &p,
                                    false,
                                    cx,
                                    |this, _w, cx| this.remove_avatar(cx),
                                ))
                            })
                            .child(widgets::button(
                                "avatar_choose",
                                if has_avatar { "Change picture" } else { "Choose picture…" },
                                BtnKind::Secondary,
                                &p,
                                false,
                                cx,
                                |this, window, cx| this.choose_avatar(window, cx),
                            )),
                    ),
            );
        let card = settings_card(&p)
            .py(px(14.))
            .gap(px(14.))
            .child(self.profile_field(
                "What should zWork call you?",
                "Your name, or whatever you'd like zWork to call you.",
                &self.profile_name_input,
            ))
            .child(self.profile_field(
                "What do you do?",
                "Your role or what you spend your days on.",
                &self.profile_work_input,
            ))
            .child(self.profile_field(
                "What else should zWork know about you?",
                "Where you work or study, the people and tools you deal with, what you're working toward.",
                &self.profile_about_input,
            ))
            .child(self.profile_field(
                "How should zWork reply?",
                "For example: keep it short, use bullet points, write in British English.",
                &self.profile_style_input,
            ))
            .child(divider(&p))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .text_size(px(11.5))
                            .text_color(p.ink_muted)
                            .child("Goes along with your chats to the AI model you use."),
                    )
                    .child(widgets::button(
                        "profile_save",
                        "Save profile",
                        BtnKind::Primary,
                        &p,
                        self.settings_busy,
                        cx,
                        |this, _w, cx| {
                            let profile = json!({
                                "name": this.profile_name_input.read(cx).value().trim().to_string(),
                                "work": this.profile_work_input.read(cx).value().trim().to_string(),
                                "about": this.profile_about_input.read(cx).value().trim().to_string(),
                                "reply_style": this.profile_style_input.read(cx).value().trim().to_string(),
                            });
                            this.save_settings_only(json!({ "profile": profile }), "Profile saved", cx);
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
                "Profile",
                "Tell zWork about yourself. It reads this at the start of every chat, so you don't have to explain it each time.",
            ))
            .child(group(&p, "Profile picture", None, picture_card))
            .child(group(&p, "About you", None, card))
            .into_any_element()
    }

    fn profile_field(&self, label: &str, hint: &str, input: &Entity<InputState>) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .w_full()
            .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(label.to_string()))
            .child(div().text_size(px(11.5)).line_height(px(17.)).text_color(p.ink_muted).child(hint.to_string()))
            .child(div().w_full().child(widgets::input_box(&p, input)))
            .into_any_element()
    }
}
