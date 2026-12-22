//! Settings page: grouped sub-nav (You / App / AI / Data / Help) with nine
//! sections styled after the original `Settings.tsx` + `AppearanceSettings.tsx`.

use std::cell::RefCell;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::app::{Root, SettingsTab, View};
use crate::cloud_auth::open_url;
use crate::model::s;
use crate::theme::Palette;
use crate::ui::views::{
    alpha, badge, clear_hover_state, confirm_action_button, confirm_delete_button, ease_smooth, fade_in, hover_bg, lerp_color, segmented, Tone,
};
use crate::ui::widgets::{self, BtnKind};

mod computer;
mod connectors;
mod extras;
mod memory;
mod skills;

// ---------------------------------------------------------------------------
// Settings-local UI state (thread local; no Root fields are added)
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Small free helpers
// ---------------------------------------------------------------------------

/// Page title block: large tight title + muted description.
fn panel_header(p: &Palette, title: &str, subtitle: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .w_full()
        .px(px(2.))
        .child(
            div()
                .text_size(px(23.))
                .line_height(px(29.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_size(px(13.5))
                .line_height(px(21.))
                .text_color(p.ink_muted)
                .child(subtitle.to_string()),
        )
}

/// Card surface: crisp white in light mode, slightly lifted paper in dark.
fn settings_card_bg(p: &Palette) -> Rgba {
    if p.is_dark {
        lerp_color(p.paper, p.paper_raised, 0.85)
    } else {
        rgba(0xffffffff)
    }
}

/// Floating settings rail behind the section nav.
fn settings_rail_bg(p: &Palette) -> Rgba {
    if p.is_dark {
        lerp_color(p.paper, p.paper_raised, 0.55)
    } else {
        rgba(0xfaf9f5ff)
    }
}

fn settings_card(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .px(px(18.))
        .rounded(px(16.))
        .border_1()
        .border_color(if p.is_dark { p.line } else { p.line_soft })
        .bg(settings_card_bg(p))
}

/// Section block: a small uppercase eyebrow (+ optional hint) above its card.
fn group(p: &Palette, title: &str, hint: Option<&str>, card: Div) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .w_full()
                .px(px(2.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink_faint)
                        .child(title.to_uppercase()),
                )
                .when_some(hint, |d, h| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(p.ink_muted)
                            .child(h.to_string()),
                    )
                }),
        )
        .child(card)
        .into_any_element()
}

fn hex_of(c: Rgba) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

fn swatch(p: &Palette, label: &str, color: Rgba) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(58.))
        .items_center()
        .gap(px(3.))
        .child(
            div()
                .size(px(58.))
                .h(px(34.))
                .rounded(px(9.))
                .bg(color)
                .border_1()
                .border_color(p.line),
        )
        .child(div().text_size(px(10.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink_soft).child(label.to_string()))
        .child(div().font_family("Consolas").text_size(px(9.5)).text_color(p.ink_faint).child(hex_of(color)))
        .into_any_element()
}

fn palette_group(p: &Palette, title: &str, items: &[(&str, Rgba)]) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w_full()
        .child(div().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(p.ink_faint).child(title.to_string()))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(10.))
                .children(items.iter().map(|(label, color)| swatch(p, label, *color))),
        )
        .into_any_element()
}

fn kbd(p: &Palette, key: &str) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(22.))
        .min_w(px(22.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_sunken)
        .font_family("Consolas")
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink_soft)
        .child(key.to_string())
        .into_any_element()
}

fn key_combo(p: &Palette, keys: &str) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .children(keys.split(' ').map(|k| kbd(p, k)))
        .into_any_element()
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

fn divider(p: &Palette) -> AnyElement {
    div().w_full().h(px(1.)).bg(p.line_soft).into_any_element()
}

/// Mini theme preview used by the Appearance tiles: a tiny page with an
/// accent dot, a title bar and three text lines.
fn theme_preview(surface: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .gap(px(5.))
        .p(px(8.))
        .bg(surface.paper)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .child(div().flex_none().size(px(7.)).rounded_full().bg(surface.chart_2))
                .child(div().w(px(28.)).h(px(4.)).rounded_full().bg(surface.ink_muted)),
        )
        .child(div().w(px(56.)).max_w(relative(0.86)).h(px(5.)).rounded_full().bg(surface.ink_soft))
        .child(div().w(px(40.)).max_w(relative(0.64)).h(px(5.)).rounded_full().bg(surface.line_strong))
        .child(div().w(px(48.)).max_w(relative(0.74)).h(px(5.)).rounded_full().bg(surface.line))
}

/// Round a chart's peak up to a clean axis top (1, 2, 2.5 or 5 × 10ⁿ).
fn nice_ceiling(v: f64) -> f64 {
    if v <= 0.0 {
        return 1.0;
    }
    let exp = v.log10().floor();
    let base = 10f64.powf(exp);
    let m = v / base;
    let nice = if m <= 1.0 {
        1.0
    } else if m <= 2.0 {
        2.0
    } else if m <= 2.5 {
        2.5
    } else if m <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * base
}

fn axis_money(v: f64) -> String {
    if v <= 0.0 {
        "$0".to_string()
    } else if v >= 10.0 {
        format!("${:.0}", v)
    } else {
        format!("${:.2}", v)
    }
}

/// Day-by-day own-key spend for the month, as a rounded bar graph with a
/// money axis, grid lines and an animated grow-in.
fn usage_daily_chart(p: &Palette, days: &[(u32, f64)]) -> Div {
    const H: f32 = 132.0;
    let peak = days.iter().map(|(_, v)| *v).fold(0.0_f64, f64::max);
    let has_spend = peak > 0.0;
    let top = nice_ceiling(peak);

    // Y axis: three labels (top / half / zero) beside the grid lines.
    let axis = div()
        .flex()
        .flex_col()
        .justify_between()
        .items_end()
        .h(px(H))
        .w(px(46.))
        .pr(px(8.))
        .text_size(px(10.5))
        .line_height(px(12.))
        .text_color(p.ink_faint)
        .when(has_spend, |d| d.child(axis_money(top)).child(axis_money(top / 2.0)).child("$0"))
        .when(!has_spend, |d| d.child("").child("").child("$0"));

    let mut plot = div()
        .relative()
        .w_full()
        .h(px(H))
        .child(div().absolute().left(px(0.)).right(px(0.)).top(px(0.)).h(px(1.)).bg(crate::ui::chat::with_alpha(p.ink, 0.06)))
        .child(div().absolute().left(px(0.)).right(px(0.)).top(relative(0.5)).h(px(1.)).bg(crate::ui::chat::with_alpha(p.ink, 0.06)))
        .child(div().absolute().left(px(0.)).right(px(0.)).bottom(px(0.)).h(px(1.)).bg(crate::ui::chat::with_alpha(p.ink, 0.12)));

    // Bars: one column per day, growing in from the baseline.
    let mut bars = div().relative().flex().flex_row().items_end().w_full().h_full();
    for (i, (_, v)) in days.iter().enumerate() {
        let ratio = if has_spend { ((v / top).clamp(0.0, 1.0)) as f32 } else { 0.0 };
        let bar: AnyElement = if *v > 0.0 {
            let id = SharedString::from(format!("usage_day_bar_{i}"));
            div()
                .w(relative(0.58))
                .min_w(px(3.))
                .rounded(px(3.))
                .bg(p.chart_1)
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(560)).with_easing(ease_smooth),
                    move |el, d| el.h(relative((ratio * d).max(0.001))),
                )
                .into_any_element()
        } else {
            div().w(relative(0.58)).min_w(px(3.)).h(px(2.)).rounded_full().bg(p.line_strong).into_any_element()
        };
        bars = bars.child(
            div()
                .flex()
                .flex_1()
                .h_full()
                .min_w(px(0.))
                .items_end()
                .justify_center()
                .child(bar),
        );
    }
    plot = plot.child(bars);
    if !has_spend {
        plot = plot.child(
            div()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .top(px(52.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.ink_muted)
                        .child("No spend recorded yet this month."),
                ),
        );
    }

    // X axis: day numbers every few columns.
    let step = if days.len() > 24 {
        5
    } else if days.len() > 12 {
        3
    } else if days.len() > 6 {
        2
    } else {
        1
    };
    let mut xaxis = div().flex().flex_row().w_full().mt(px(6.));
    for (i, (day, _)) in days.iter().enumerate() {
        let show = i == 0 || ((*day as usize - 1) % step == 0);
        let text = if show { day.to_string() } else { String::new() };
        xaxis = xaxis.child(
            div()
                .flex()
                .flex_1()
                .min_w(px(0.))
                .justify_center()
                .text_size(px(10.5))
                .line_height(px(12.))
                .text_color(p.ink_faint)
                .child(text),
        );
    }

    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(2.))
        .w_full()
        .child(axis)
        .child(div().flex().flex_col().flex_1().min_w(px(0.)).child(plot).child(xaxis))
}

// ---------------------------------------------------------------------------

impl Root {
    /// One setting row inside a divided Settings card: `py-3.5`, label 13px
    /// medium + hint 11.5px muted on the left, control on the right.
    pub(super) fn setting_row(&self, title: &str, desc: &str, control: AnyElement) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_row()
            .flex_wrap() // a wide control moves below its label
            .items_center()
            .justify_between()
            .gap(px(16.))
            .w_full()
            .py(px(14.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(150.))
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(title.to_string()),
                    )
                    .when(!desc.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(17.))
                                .text_color(p.ink_muted)
                                .child(desc.to_string()),
                        )
                    }),
            )
            .child(div().flex().flex_none().items_center().gap(px(8.)).child(control))
            .into_any_element()
    }

    fn value_row(&self, label: &str, value: &str, mono: bool) -> AnyElement {
        let p = self.palette;
        let mut v = div()
            .text_size(px(12.5))
            .text_color(p.ink_soft)
            .min_w(px(0.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .max_w(px(420.));
        if mono {
            v = v.font_family("Consolas").text_size(px(11.5));
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .w_full()
            .py(px(7.))
            .child(div().flex_none().text_size(px(13.)).text_color(p.ink_soft).child(label.to_string()))
            .child(v.child(value.to_string()))
            .into_any_element()
    }

    pub(super) fn pref_toggle_row(&self, id: &'static str, title: &str, desc: &str, key: &'static str, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let control = widgets::toggle(id, on, &p, cx, move |this, val, _w, cx| {
            match key {
                "web_search" => this.prefs.web_search = val,
                "plan_mode" => this.prefs.plan_mode = val,
                "auto_approve_destructive" => this.prefs.auto_approve_destructive = val,
                "notifications" => this.prefs.notifications = val,
                "show_finance" => this.prefs.show_finance = Some(val),
                _ => {}
            }
            this.prefs.save(&this.prefs_path);
            cx.notify();
        });
        self.setting_row(title, desc, control)
    }

    fn settings_toggle_row(&self, id: &'static str, title: &str, desc: &str, key: &'static str, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let control = widgets::toggle(id, on, &p, cx, move |this, val, _w, cx| {
            this.save_settings_only(json!({ key: val }), "Saved", cx);
        });
        self.setting_row(title, desc, control)
    }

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

    pub(crate) fn render_settings(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            SettingsTab::Appearance => self.settings_appearance(cx),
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
            .bg(p.paper)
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

    // -----------------------------------------------------------------------
    // Profile
    // -----------------------------------------------------------------------

    fn settings_profile(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
                            .child("Only you and the AI model you use see this."),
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

    // -----------------------------------------------------------------------
    // Account
    // -----------------------------------------------------------------------

    fn settings_account(&self, cx: &mut Context<Self>) -> AnyElement {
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

    // -----------------------------------------------------------------------
    // Keyboard shortcuts
    // -----------------------------------------------------------------------

    fn settings_keys(&self) -> AnyElement {
        let p = self.palette;
        let groups: [(&str, &[(&str, &str)]); 3] = [
            (
                "Chats",
                &[
                    ("New chat", "Ctrl N"),
                    ("Send message", "Enter"),
                    ("New line", "Shift Enter"),
                ],
            ),
            (
                "Navigation",
                &[
                    ("Toggle sidebar", "Ctrl B"),
                    ("Focus composer", "Ctrl L"),
                    ("Search", "Ctrl K"),
                    ("Open Settings", "Ctrl ,"),
                ],
            ),
            ("App", &[("Quit zWork", "Ctrl Q")]),
        ];
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Keyboard shortcuts",
                "Ways to get around zWork without the mouse.",
            ));
        for (title, rows) in groups {
            let mut card = settings_card(&p);
            for (i, (label, keys)) in rows.iter().enumerate() {
                if i > 0 {
                    card = card.child(divider(&p));
                }
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .w_full()
                        .py(px(12.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(label.to_string()),
                        )
                        .child(key_combo(&p, keys)),
                );
            }
            col = col.child(group(&p, title, None, card));
        }
        col.into_any_element()
    }

    // -----------------------------------------------------------------------
    // General
    // -----------------------------------------------------------------------

    fn settings_general(&self, cx: &mut Context<Self>) -> AnyElement {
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
                "Skip the approval card for risky tools. Off is safer.",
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

    // -----------------------------------------------------------------------
    // Appearance
    // -----------------------------------------------------------------------

    fn theme_tile(&self, label: &'static str, value: &'static str, mode: u8, cx: &mut Context<Root>) -> AnyElement {
        let p = self.palette;
        let selected = self.prefs.theme == value;
        let base = p.paper;
        let hover = p.paper.blend(p.overlay_hover);
        hover_bg(format!("theme_tile_{value}"), base, hover, cx, move |el, cx| {
            let light = Palette::light();
            let dark = Palette::dark();
            // ThemeTiles preview: 100×62 mini page with an accent dot and text lines.
            let mut frame = div()
                .flex()
                .flex_row()
                .flex_none()
                .w(px(100.))
                .h(px(62.))
                .rounded(px(8.))
                .overflow_hidden()
                .border_1()
                .border_color(p.line);
            if mode == 0 {
                frame = frame.child(theme_preview(&light));
            } else if mode == 1 {
                frame = frame.child(theme_preview(&dark));
            } else {
                frame = frame.child(theme_preview(&light)).child(theme_preview(&dark));
            }
            el.flex()
                .flex_col()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .p(px(6.))
                .rounded(px(12.))
                .border_2()
                .border_color(if selected { p.ink } else { alpha(p.line, 0.0) })
                .cursor_pointer()
                .active(move |s| s.opacity(0.92))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    this.set_theme(value, cx);
                }))
                .child(frame)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                .text_color(if selected { p.ink } else { p.ink_soft })
                                .child(label),
                        )
                        .when(selected, |d| d.child(widgets::icon(IconName::Check, p.ink, 13.))),
                )
        })
    }

    fn settings_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let tiles = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(8.))
            .w_full()
            .child(self.theme_tile("System", "system", 2, cx))
            .child(self.theme_tile("Light", "light", 0, cx))
            .child(self.theme_tile("Dark", "dark", 1, cx));

        let light = Palette::light();
        let dark = Palette::dark();
        let active = if p.is_dark { dark } else { light };
        let swatches = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .w_full()
            .child(palette_group(
                &p,
                "Surfaces",
                &[
                    ("paper", p.paper),
                    ("paper-soft", p.paper_soft),
                    ("raised", p.paper_raised),
                    ("sunken", p.paper_sunken),
                    ("sidebar", p.paper_sidebar),
                ],
            ))
            .child(palette_group(
                &p,
                "Text",
                &[
                    ("ink", p.ink),
                    ("ink-soft", p.ink_soft),
                    ("ink-muted", p.ink_muted),
                    ("ink-faint", p.ink_faint),
                ],
            ))
            .child(palette_group(
                &p,
                "Lines",
                &[("line", p.line), ("line-soft", p.line_soft), ("line-strong", p.line_strong)],
            ))
            .child(palette_group(
                &p,
                "Accent & status",
                &[
                    ("accent", p.accent),
                    ("success", p.success),
                    ("warning", p.warning),
                    ("error", p.error),
                    ("info", p.info),
                ],
            ))
            .child(palette_group(
                &p,
                "Chart series",
                &[
                    ("chart-1", p.chart_1),
                    ("chart-2", p.chart_2),
                    ("chart-3", p.chart_3),
                    ("chart-4", p.chart_4),
                    ("chart-5", p.chart_5),
                ],
            ));

        let theme_card = settings_card(&p)
            .py(px(14.))
            .gap(px(10.))
            .child(tiles)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.ink_muted)
                    .child("Click a tile to switch instantly. Your choice is saved on this computer."),
            );
        let palette_card = settings_card(&p)
            .py(px(14.))
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(badge(&p, if active.is_dark { "Parchment · Dark" } else { "Parchment · Light" }, Tone::Neutral))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.ink_muted)
                            .child("Every color in zWork comes from this set of tokens."),
                    ),
            )
            .child(swatches)
            .child(divider(&p))
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.))
                    .text_color(p.ink_muted)
                    .child("Light and dark share the same chart series order: blue, terracotta, teal, ochre, violet."),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Appearance",
                "Pick a color mode. Parchment is the default palette, in light and dark.",
            ))
            .child(group(&p, "Theme", Some("System follows your computer's light or dark setting."), theme_card))
            .child(group(&p, "Current palette", None, palette_card))
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Models
    // -----------------------------------------------------------------------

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

    fn settings_models(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            let controls = confirm_delete_button(
                format!("del_custom_{id}"),
                format!("settings_cm_del_{id}"),
                "Remove",
                &p,
                cx,
                move |this, _w, cx| this.delete_custom_model(&del_id, cx),
            );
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
                    .child(div().flex().flex_row().items_center().gap(px(6.)).children(controls)),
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

    // -----------------------------------------------------------------------
    // Usage & plan
    // -----------------------------------------------------------------------

    // -----------------------------------------------------------------------
    // Privacy
    // -----------------------------------------------------------------------

    fn settings_privacy(&self, cx: &mut Context<Self>) -> AnyElement {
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

    // -----------------------------------------------------------------------
    // Help & about
    // -----------------------------------------------------------------------

    fn settings_about(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
}
