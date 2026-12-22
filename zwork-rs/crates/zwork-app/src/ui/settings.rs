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
use crate::open::open_url;
use crate::model::s;
use crate::theme::Palette;
use crate::ui::views::{
    alpha, badge, clear_hover_state, confirm_action_button, confirm_delete_button, ease_smooth, fade_in, hover_bg, lerp_color, segmented, Tone,
};
use crate::ui::widgets::{self, BtnKind};

mod about;
mod account;
pub(crate) mod appearance;
mod computer;
mod connectors;
mod extras;
mod general;
mod keys;
mod memory;
mod models;
mod privacy;
mod profile;
mod shell;
mod skills;

pub(crate) use keys::shortcut_list;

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

fn divider(p: &Palette) -> AnyElement {
    div().w_full().h(px(1.)).bg(p.line_soft).into_any_element()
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
                "plan_mode" => this.prefs.switch_mode("plan", val),
                "auto_approve_destructive" => this.prefs.switch_mode("full", val),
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
}
