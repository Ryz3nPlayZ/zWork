//! The Settings window: the list of pages and the one that is open.

use super::*;

/// The pages of Settings, in groups that belong together.
const GROUPS: [&[(SettingsTab, &str, IconName)]; 4] = [
    &[
        (SettingsTab::Profile, "Profile", IconName::UserRound),
        (SettingsTab::Account, "Account", IconName::CircleUser),
        (SettingsTab::Usage, "Usage & plan", IconName::ChartLine),
    ],
    &[
        (SettingsTab::General, "General", IconName::SlidersHorizontal),
        (SettingsTab::Appearance, "Appearance", IconName::Palette),
        (SettingsTab::Keys, "Keyboard shortcuts", IconName::Keyboard),
    ],
    &[
        (SettingsTab::Models, "Models", IconName::Cpu),
        (SettingsTab::Memory, "Memory", IconName::Brain),
        (SettingsTab::Connectors, "Connectors", IconName::Component),
        (SettingsTab::Skills, "Skills", IconName::WandSparkles),
        (SettingsTab::Computer, "Computer access", IconName::LayoutDashboard),
    ],
    &[
        (SettingsTab::Privacy, "Privacy", IconName::ShieldCheck),
        (SettingsTab::About, "Help & about", IconName::LifeBuoy),
    ],
];

impl Root {
    pub(crate) fn open_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        clear_hover_state();
        self.settings_tab = tab;
        self.settings_error = None;
        extras::reset();
        match tab {
            SettingsTab::Computer => self.computer_open(cx),
            SettingsTab::Connectors => self.connectors_open(cx),
            SettingsTab::Skills => self.skills_open(cx),
            SettingsTab::Memory => self.memory_open(cx),
            _ => {}
        }
        cx.notify();
    }

    /// Back to the page Settings was opened from.
    pub(crate) fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        clear_hover_state();
        match self.settings_from.clone() {
            (View::Projects, Some(project)) => self.open_project(&project, window, cx),
            (view, _) => self.open_view(view, window, cx),
        }
    }

    /// The list of settings pages. It takes the place of the sidebar while Settings is open.
    pub(crate) fn render_settings_rail(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let row = |id: String, label: &'static str, icon: IconName, active: bool, window: &mut Window, cx: &mut Context<Root>, f: page::Act| {
            let feel = motion::Feel::new(motion::key("settings.rail", id.clone()), window, cx);
            let fx = feel.sample(window, cx);
            let ring = page::focus_ring_inside(&p);
            let rest = if active { p.overlay_selected } else { motion::clear(p.overlay_hover) };
            let fg = motion::mix_rgb(if active { p.ink } else { p.ink_muted }, p.ink, fx.hover);
            page::done(
                page::clickable(SharedString::from(id), label, &p, cx, move |this, w, cx| f(this, w, cx))
                    .aria_selected(active)
                    .focus_visible(move |s| s.shadow(ring))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .bg(motion::mix(rest, if active { p.overlay_selected } else { p.overlay_hover }, fx.hover))
                    .opacity(fx.press_opacity())
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(fg)
                    .on_hover(feel.on_hover())
                    .on_mouse_down(MouseButton::Left, feel.on_down())
                    .on_mouse_up(MouseButton::Left, feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, feel.on_up())
                    .child(div().flex().flex_none().justify_center().w(px(20.)).child(widgets::icon(icon, fg, 16.)))
                    .child(label),
            )
        };
        let mut nav = div().flex().flex_col().w_full().px(px(8.)).pb(px(8.));
        for (i, group) in GROUPS.iter().enumerate() {
            let mut part = div().flex().flex_col().when(i > 0, |d| d.mt(px(12.)));
            for (tab, label, icon) in group.iter() {
                let tab = *tab;
                let id = format!("settings_nav_{tab:?}");
                part = part.child(row(id, label, *icon, self.settings_tab == tab, window, cx, page::act(move |this, _, cx| this.open_settings_tab(tab, cx))));
            }
            nav = nav.child(part);
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            // The search button floats at the right of this strip.
            .child(div().flex_none().h(px(52.)))
            .child(div().occlude().flex_none().px(px(8.)).pb(px(12.)).child(row(
                "settings_back".into(),
                "Settings",
                IconName::ArrowLeft,
                false,
                window,
                cx,
                page::act(|this, window, cx| this.leave_settings(window, cx)),
            )))
            // Scrolls by itself, so a very short window still reaches the last pages.
            .child(div().id("settings_rail").occlude().flex_1().min_h(px(0.)).overflow_y_scroll().child(nav))
            .into_any_element()
    }

    pub(crate) fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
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

        let mut pane = div().flex().flex_col().gap(px(24.)).w_full().max_w(px(page::SETTINGS_W + 48.)).px(px(24.)).pt(px(4.)).pb(px(64.));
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

        div()
            .id("settings_scroll")
            .size_full()
            .overflow_y_scroll()
            .child(div().w_full().flex().justify_center().child(pane))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_settings_page_fits_the_shortest_window() {
        let rows: usize = GROUPS.iter().map(|g| g.len()).sum();
        assert_eq!(rows, 13);
        let top = 52. + 32. + 12.;
        let height = top + rows as f32 * 32. + (GROUPS.len() - 1) as f32 * 12. + 8.;
        assert!(height <= 560., "{height}");
    }
}
