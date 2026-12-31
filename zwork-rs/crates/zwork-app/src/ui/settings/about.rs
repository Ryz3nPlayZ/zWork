//! Help & about.

use super::connectors::error_line;
use super::extras::with;
use super::*;
use crate::app::api_error_text;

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
            .child(self.setting_row(
                "Guides",
                "Common jobs, step by step.",
                widgets::button("about_guides", "Open", BtnKind::Secondary, &p, false, cx, |_this, _w, _cx| {
                    let _ = open_url("https://tryzwork.app/guides");
                }),
            ))
            .child(divider(&p))
            .child(self.problem_row(cx));

        let links_card = settings_card(&p)
            .py(px(14.))
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(20.))
                    .text_color(p.ink_soft)
                    .child("zWork is open source. Follow along or suggest a feature on GitHub."),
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

    // -- Help: report a problem ------------------------------------------------

    fn logs_open(&self, cx: &mut Context<Self>) {
        with(|s| s.logs_error = None);
        self.extras_run(cx, |api, _ping| async move {
            if let Err(e) = api.post("/api/logs/open", json!({})).await {
                with(|s| s.logs_error = Some(api_error_text(&e)));
            }
        });
    }

    fn problem_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let error = with(|s| s.logs_error.clone());
        let controls = div()
            .flex()
            .flex_row()
            .gap(px(6.))
            .child(widgets::button("logs_open", "Open log folder", BtnKind::Secondary, &p, false, cx, |this, _w, cx| this.logs_open(cx)))
            .child(widgets::button("report_problem", "Report", BtnKind::Primary, &p, false, cx, |this, window, cx| {
                clear_hover_state();
                this.report_open(None, window, cx)
            }));
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(self.setting_row("Report a problem", "Something not working, or missing? Tell the zWork team.", controls.into_any_element()))
            .children(error.map(|e| div().pb(px(12.)).child(error_line(&p, e))))
            .into_any_element()
    }
}
