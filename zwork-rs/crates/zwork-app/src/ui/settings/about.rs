//! Help & about, with "Send logs".

use super::connectors::error_line;
use super::extras::{str_of, with};
use super::*;
use crate::app::api_error_text;
use crate::ui::views::{ui_expanded, ui_set_expanded};

impl Root {
    pub(super) fn settings_about(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let os = s(&self.me, "os");
        let cwd = s(&self.me, "cwd");
        let online = self.backend_ready;
        let platform = if os.is_empty() { "Desktop".to_string() } else { os };

        let about_card = settings_card(&p)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .py(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(44.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.paper_sunken)
                            .child(widgets::icon(IconName::Sparkles, p.ink, 20.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child("zWork"))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.ink_muted)
                                    .child(format!("Desktop · Version {}", env!("CARGO_PKG_VERSION"))),
                            ),
                    )
                    .child(badge(
                        &p,
                        if online { "Engine online" } else { "Engine offline" },
                        if online { Tone::Success } else { Tone::Error },
                    )),
            )
            .child(divider(&p))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .py(px(6.))
                    .child(self.value_row("Version", &format!("Desktop {}", env!("CARGO_PKG_VERSION")), false))
                    .child(self.value_row(
                        "Engine",
                        if online { "Running" } else { "Not reachable right now" },
                        false,
                    ))
                    .child(self.value_row("Platform", &platform, false))
                    .when(!cwd.is_empty(), |d| d.child(self.value_row("Workspace", &cwd, true))),
            );

        let help_card = settings_card(&p)
            .child(self.setting_row(
                "Ask zWork",
                "Open a chat and describe what you're trying to do. zWork can walk you through it.",
                widgets::button("about_open_chat", "Open chat", BtnKind::Secondary, &p, false, cx, |this, window, cx| {
                    clear_hover_state();
                    this.open_view(View::Chat, window, cx);
                }),
            ))
            .child(divider(&p))
            .child(self.setting_row(
                "Keyboard shortcuts",
                "Every shortcut that works from anywhere in zWork.",
                widgets::button("about_open_keys", "View shortcuts", BtnKind::Secondary, &p, false, cx, |this, _w, cx| {
                    clear_hover_state();
                    this.settings_tab = SettingsTab::Keys;
                    cx.notify();
                }),
            ))
            .child(divider(&p))
            .child(self.logs_rows(cx));

        let links_card = settings_card(&p)
            .py(px(14.))
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(20.))
                    .text_color(p.ink_soft)
                    .child("zWork is open source. Follow along, report a problem, or suggest a feature on GitHub."),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(widgets::button("about_github", "Open GitHub repo", BtnKind::Secondary, &p, false, cx, |_this, _w, _cx| {
                        let _ = open_url("https://github.com/Ryz3nPlayZ/zWork");
                    }))
                    .child(widgets::button("about_site", "Visit the website", BtnKind::Ghost, &p, false, cx, |_this, _w, _cx| {
                        let _ = open_url("https://tryzwork.app");
                    })),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Help & about",
                "Updates, the version you have, and help when something goes wrong.",
            ))
            .child(group(&p, "About zWork", None, about_card))
            .child(group(&p, "Need a hand?", None, help_card))
            .child(group(&p, "Links", None, links_card))
            .into_any_element()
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
}
