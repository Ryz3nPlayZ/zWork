//! The Settings window: the list of pages and the one that is open.

use super::*;

/// Floating settings rail behind the section nav.
fn settings_rail_bg(p: &Palette) -> Rgba {
    if p.is_dark {
        lerp_color(p.paper, p.paper_raised, 0.55)
    } else {
        lerp_color(p.paper, rgba(0xffffffff), 0.62)
    }
}

impl Root {
    /// One row of the grouped settings sub-nav. The active row gets a lifted
    /// pill with an eased background; inactive rows ease their hover fill.
    fn settings_nav_item(&self, tab: SettingsTab, label: &'static str, icon: IconName, cx: &mut Context<Root>) -> AnyElement {
        let p = self.palette;
        let active = self.settings_tab == tab;
        let rail = settings_rail_bg(&p);
        let go = move |this: &mut Root, _w: &mut Window, cx: &mut Context<Root>| {
            clear_hover_state();
            this.settings_tab = tab;
            this.settings_error = None;
            extras::reset();
            if tab == SettingsTab::Computer {
                this.computer_open(cx);
            }
            if tab == SettingsTab::Connectors {
                this.connectors_open(cx);
            }
            if tab == SettingsTab::Skills {
                this.skills_open(cx);
            }
            if tab == SettingsTab::Memory {
                this.memory_open(cx);
            }
            cx.notify();
        };
        if active {
            let selected = if p.is_dark {
                lerp_color(rail, rgba(0xffffffff), 0.07)
            } else {
                rgba(0xffffffff)
            };
            let border = if p.is_dark { p.line } else { p.line_soft };
            let el = div()
                .id(SharedString::from(format!("settings_nav_sel_{tab:?}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .w_full()
                .h(px(32.))
                .px(px(9.))
                .rounded(px(9.))
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| go(this, window, cx)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .text_size(px(15.))
                        .text_color(p.ink)
                        .child(icon),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child(label),
                );
            return el
                .bg(selected)
                .active(move |s| s.opacity(0.9))
                .with_animation(
                    format!("settings_nav_pill_{tab:?}"),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_smooth),
                    move |el, d| el.bg(lerp_color(rail, selected, d)),
                )
                .into_any_element();
        }
        let hover = rail.blend(p.overlay_hover);
        hover_bg(format!("settings_nav_{tab:?}"), rail, hover, cx, move |el, cx| {
            el.flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .w_full()
                .h(px(32.))
                .px(px(9.))
                .rounded(px(9.))
                .cursor_pointer()
                .active(move |s| s.bg(rail.blend(p.overlay_selected)))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| go(this, window, cx)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .text_size(px(15.))
                        .text_color(p.ink_muted)
                        .hover(move |s| s.text_color(p.ink))
                        .child(icon),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.ink_muted)
                        .hover(move |s| s.text_color(p.ink))
                        .child(label),
                )
        })
    }

    pub(crate) fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let rail_bg = settings_rail_bg(&p);
        let groups: [(&str, &[(SettingsTab, &str, IconName)]); 6] = [
            (
                "YOU",
                &[
                    (SettingsTab::Profile, "Profile", IconName::UserRound),
                    (SettingsTab::Account, "Account", IconName::CircleUser),
                    (SettingsTab::Usage, "Usage & plan", IconName::ChartLine),
                ],
            ),
            (
                "APP",
                &[
                    (SettingsTab::General, "General", IconName::SlidersHorizontal),
                    (SettingsTab::Appearance, "Appearance", IconName::Palette),
                    (SettingsTab::Keys, "Keyboard shortcuts", IconName::Keyboard),
                ],
            ),
            ("AI", &[(SettingsTab::Models, "Models", IconName::Cpu), (SettingsTab::Memory, "Memory", IconName::Brain)]),
            (
                "WHAT ZWORK CAN USE",
                &[
                    (SettingsTab::Connectors, "Connectors", IconName::Component),
                    (SettingsTab::Skills, "Skills", IconName::WandSparkles),
                    (SettingsTab::Computer, "Computer access", IconName::LayoutDashboard),
                ],
            ),
            ("DATA", &[(SettingsTab::Privacy, "Privacy", IconName::ShieldCheck)]),
            ("HELP", &[(SettingsTab::About, "Help & about", IconName::LifeBuoy)]),
        ];

        // Rail header: who you are, with your picture (or initials).
        let (display, sub, initials_text) = self.account_identity();
        let profile_block = div()
            .id("settings_rail_profile")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .p(px(7.))
            .rounded(px(11.))
            .cursor_pointer()
            .hover(move |s| s.bg(rail_bg.blend(p.overlay_hover)))
            .active(move |s| s.opacity(0.9))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                clear_hover_state();
                this.settings_tab = SettingsTab::Profile;
                this.settings_error = None;
                cx.notify();
            }))
            .child(widgets::avatar(
                self.avatar_file().as_deref(),
                &initials_text,
                36.0,
                &p,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(13.))
                            .line_height(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(display),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(p.ink_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(sub),
                    ),
            );

        let rail_border = if p.is_dark { p.line } else { p.line_soft };
        let mut nav = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .child(profile_block)
            .child(div().flex_none().h(px(1.)).bg(p.line_soft).mx(px(4.)).my(px(10.)));
        for (gi, (group_name, items)) in groups.iter().enumerate() {
            if gi > 0 {
                nav = nav.child(div().flex_none().h(px(10.)));
            }
            nav = nav.child(
                div()
                    .flex()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .h(px(22.))
                    .px(px(9.))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink_faint)
                            .child(group_name.to_string()),
                    ),
            );
            for (tab, label, icon) in items.iter() {
                nav = nav.child(self.settings_nav_item(*tab, label, *icon, cx));
            }
        }

        let body = match self.settings_tab {
            SettingsTab::Profile => self.settings_profile(window, cx),
            SettingsTab::Account => self.settings_account(cx),
            SettingsTab::General => self.settings_general(cx),
            SettingsTab::Appearance => self.settings_appearance(window, cx),
            SettingsTab::Models => self.settings_models(window, cx),
            SettingsTab::Usage => self.settings_usage(cx),
            SettingsTab::Computer => self.settings_computer(cx),
            SettingsTab::Connectors => self.settings_connectors(window, cx),
            SettingsTab::Skills => self.settings_skills(window, cx),
            SettingsTab::Memory => self.settings_memory(window, cx),
            SettingsTab::Privacy => self.settings_privacy(cx),
            SettingsTab::Keys => self.settings_keys(),
            SettingsTab::About => self.settings_about(window, cx),
        };

        let mut pane = div().flex().flex_col().gap(px(26.)).w_full().max_w(px(700.)).pb(px(48.));
        if let Some(err) = self.settings_error.clone() {
            pane = pane.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(alpha(p.error, 0.40))
                    .bg(alpha(p.error, 0.10))
                    .text_size(px(12.5))
                    .text_color(p.ink)
                    .child(widgets::icon(IconName::CircleAlert, p.error, 15.))
                    .child(err),
            );
        }
        pane = pane.child(fade_in(
            div().flex().flex_col().w_full().child(body),
            format!("settings_body_{:?}", self.settings_tab),
            180,
            6.0,
        ));

        // Header row: back button + title; the remaining width drags the window.
        let header = div()
            .id("settings_header")
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(52.))
            .px(px(24.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(hover_bg(
                        "settings_back".into(),
                        alpha(p.paper, 0.0),
                        p.paper.blend(p.overlay_hover),
                        cx,
                        move |el, cx| {
                            el.flex()
                                .flex_row()
                                .flex_none()
                                .items_center()
                                .gap(px(5.))
                                .h(px(30.))
                                .px(px(9.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .active(move |s| s.bg(p.overlay_selected))
                                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                                    clear_hover_state();
                                    this.open_view(View::Chat, window, cx);
                                }))
                                .child(widgets::icon(IconName::ArrowLeft, p.ink_muted, 14.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.ink_soft)
                                        .child("Back to chat"),
                                )
                        },
                    ))
                    .child(div().flex_none().w(px(1.)).h(px(18.)).bg(p.line_soft))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("Settings"),
                    ),
            )
            .child(
                div()
                    .id("settings_header_drag")
                    .flex()
                    .flex_1()
                    .h_full()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _ev: &MouseDownEvent, window, _cx| {
                            window.start_window_move();
                        }),
                    ),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .flex_row()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .w_full()
                            .max_w(px(1060.))
                            .h_full()
                            .px(px(24.))
                            .py(px(20.))
                            .gap(px(28.))
                            .child(
                                // Scrolls by itself, so a short window still reaches the last tabs.
                                div()
                                    .flex_none()
                                    .w(px(236.))
                                    .h_full()
                                    .p(px(10.))
                                    .rounded(px(16.))
                                    .border_1()
                                    .border_color(rail_border)
                                    .bg(rail_bg)
                                    .child(div().id("settings_rail_scroll").size_full().overflow_y_scroll().child(nav)),
                            )
                            .child(
                                div()
                                    .id("settings_scroll")
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h_full()
                                    .overflow_y_scroll()
                                    .child(pane),
                            ),
                    ),
            )
            .into_any_element()
    }
}
