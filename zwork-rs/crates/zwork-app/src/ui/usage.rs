//! Settings -> Usage: cloud plan usage (analytics summary), activity chart,
//! past-year heatmap, and the local month's spend breakdown.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{Datelike, Duration as ChronoDuration, NaiveDate, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::Value;

use crate::app::Root;
use crate::theme::Palette;
use crate::ui::views::{alpha, ease_smooth, segmented, Tone};
use crate::ui::widgets::{self, BtnKind};

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn usage_card(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(16.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper)
        .p(px(16.))
}

fn panel_header(p: &Palette, title: &str, subtitle: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .w_full()
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(p.ink_muted)
                .child(subtitle.to_string()),
        )
}

fn commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn format_count(n: u64) -> String {
    if n >= 10_000 {
        let compact = n as f64 / 1000.0;
        if compact >= 1000.0 {
            format!("{:.1}M", compact / 1000.0)
        } else {
            format!("{compact:.1}K")
        }
    } else {
        commas(n)
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", commas(n), if n == 1 { one } else { many })
}

fn as_num(v: &Value, key: &str) -> f64 {
    v.get(key)
        .and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|i| i as f64)))
        .unwrap_or(0.0)
}

fn as_u64(v: &Value, key: &str) -> u64 {
    v.get(key)
        .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f.max(0.0).round() as u64)))
        .unwrap_or(0)
}

fn money(n: f64) -> String {
    if n > 0.0 && n < 0.005 {
        "under 1¢".into()
    } else if (n.fract()).abs() < 1e-9 {
        format!("${n:.0}")
    } else {
        format!("${n:.2}")
    }
}

fn tier_of(root: &Root, summary: &Value) -> String {
    summary
        .get("user")
        .and_then(|u| u.get("tier"))
        .and_then(Value::as_str)
        .or_else(|| root.user.as_ref().and_then(|u| u.get("tier")).and_then(Value::as_str))
        .unwrap_or("free")
        .to_string()
}

fn utc_today() -> NaiveDate {
    Utc::now().date_naive()
}

#[derive(Clone, Copy)]
struct DayPoint {
    date: NaiveDate,
    roots: u64,
}

/// One entry per day for the last `days` days, oldest first; missing days are zero.
fn last_days(days: i64, rows: Option<&Vec<Value>>) -> Vec<DayPoint> {
    let mut by_day: HashMap<String, u64> = HashMap::new();
    if let Some(rows) = rows {
        for r in rows {
            if let Some(day) = r.get("day").and_then(Value::as_str) {
                by_day.insert(day.to_string(), as_u64(r, "roots"));
            }
        }
    }
    let today = utc_today();
    (0..days)
        .map(|i| {
            let date = today - ChronoDuration::days(days - 1 - i);
            let key = date.format("%Y-%m-%d").to_string();
            DayPoint {
                date,
                roots: by_day.get(&key).copied().unwrap_or(0),
            }
        })
        .collect()
}

fn status_tag(p: &Palette, label: &str, tone: Tone) -> AnyElement {
    let dot = match tone {
        Tone::Error => p.error,
        _ => p.warning,
    };
    div()
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .h(px(18.))
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(p.line)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .line_height(px(16.))
        .text_color(p.ink)
        .child(div().flex_none().size(px(6.)).rounded_full().bg(dot))
        .child(label.to_string())
        .into_any_element()
}

#[derive(Clone, Copy)]
enum NoticeAction {
    SignIn,
    RetryAnalytics,
    RetryUsage,
}

fn notice_card(
    p: &Palette,
    icon: IconName,
    text: String,
    action: Option<(&'static str, BtnKind, NoticeAction)>,
    cx: &mut Context<Root>,
) -> AnyElement {
    let mut card = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .w_full()
        .rounded(px(16.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper)
        .px(px(20.))
        .py(px(16.))
        .text_size(px(13.))
        .text_color(p.ink_muted)
        .child(widgets::icon(icon, p.ink_muted, 16.))
        .child(div().flex_1().min_w(px(200.)).child(text));
    if let Some((label, kind, action)) = action {
        card = card.child(widgets::button(
            "usage_notice_action",
            label,
            kind,
            p,
            false,
            cx,
            move |this, _w, cx| match action {
                NoticeAction::SignIn => this.login_google(cx),
                NoticeAction::RetryAnalytics => this.retry_analytics(cx),
                NoticeAction::RetryUsage => this.retry_usage(cx),
            },
        ));
    }
    card.into_any_element()
}

fn loading_row(p: &Palette, text: &str) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .py(px(12.))
        .text_size(px(13.))
        .text_color(p.ink_muted)
        .child(widgets::icon(IconName::LoaderCircle, p.ink_muted, 16.))
        .child(text.to_string())
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Gauges
// ---------------------------------------------------------------------------

/// Rounded 240° gauge track + used arc (GaugeArc.tsx): from math 210° to -30°,
/// which arches over the top and leaves the gap at the bottom.
fn gauge_arc(p: &Palette, pct: f32, color: Rgba) -> AnyElement {
    let track = p.ink.opacity(0.14);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 4.0 || h <= 4.0 {
                return;
            }
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let cx = ox + w * 0.5;
            let cy = oy + w * 0.5;
            let r = w * 0.5 - 2.0;
            let stroke = 11.0;
            let at = |deg: f32| -> Point<Pixels> {
                let a = deg.to_radians();
                point(px(cx + r * a.cos()), px(cy - r * a.sin()))
            };
            // Track.
            let mut b = PathBuilder::stroke(px(stroke));
            if let PathStyle::Stroke(o) = &mut b.style {
                o.line_cap = LineCap::Round;
            }
            b.move_to(at(210.0));
            let steps = 64;
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                b.line_to(at(210.0 - 240.0 * t));
            }
            if let Ok(path) = b.build() {
                window.paint_path(path, solid_background(Hsla::from(track)));
            }
            // Used slice.
            let frac = (pct / 100.0).clamp(0.0, 1.0);
            if frac > 0.0 {
                let span = 240.0 * frac;
                let mut ub = PathBuilder::stroke(px(stroke));
                if let PathStyle::Stroke(o) = &mut ub.style {
                    o.line_cap = LineCap::Round;
                }
                ub.move_to(at(210.0));
                let usteps = ((steps as f32) * frac).ceil().max(2.0) as usize;
                for i in 1..=usteps {
                    let t = i as f32 / usteps as f32;
                    ub.line_to(at(210.0 - span * t));
                }
                if let Ok(path) = ub.build() {
                    window.paint_path(path, solid_background(Hsla::from(color)));
                }
            }
        },
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .into_any_element()
}

// ---------------------------------------------------------------------------
// Messages trend chart
// ---------------------------------------------------------------------------

fn trace_smooth(b: &mut PathBuilder, pts: &[(f32, f32)]) {
    if pts.is_empty() {
        return;
    }
    let at = |x: f32, y: f32| point(px(x), px(y));
    b.move_to(at(pts[0].0, pts[0].1));
    if pts.len() == 1 {
        return;
    }
    for i in 0..pts.len() - 1 {
        let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = if i + 2 >= pts.len() { pts[pts.len() - 1] } else { pts[i + 2] };
        let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) /6.0);
        let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) /6.0);
        b.cubic_bezier_to(at(p2.0, p2.1), at(c1.0, c1.1), at(c2.0, c2.1));
    }
}

fn trend_chart(p: &Palette, data: &[DayPoint], range: u8) -> AnyElement {
    const PLOT_H: f32 = 150.0;
    let peak = data.iter().map(|d| d.roots).max().unwrap_or(0);
    // Integer axis with five ticks (0..4 for a single message, matching the
    // upstream chart's integer rounding).
    let y_top: f64 = if peak <= 4 {
        4.0
    } else {
        let step = ((peak as f64) / 4.0).ceil().max(1.0);
        step * 4.0
    };
    let data_owned = data.to_vec();
    let ink = p.ink;

    let plot = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 2.0 || h <= 2.0 || data_owned.is_empty() {
                return;
            }
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);

            // Dashed horizontal grid at the five tick levels.
            let grid = Hsla::from(ink.opacity(0.09));
            for level in 0..=4 {
                let y = (oy + h * (level as f32 / 4.0)).round();
                let mut x = 0.0_f32;
                while x < w {
                    let seg = 2.0_f32.min(w - x);
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox + x), px(y)), size(px(seg), px(1.0))),
                        grid,
                    ));
                    x += 5.0;
                }
            }

            let n = data_owned.len();
            let pad_x = 2.0_f32.min(w * 0.02);
            let plot_top = oy + 2.0;
            let plot_bottom = oy + h - 2.0;
            let nh = (plot_bottom - plot_top).max(1.0);
            let pts: Vec<(f32, f32)> = data_owned
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let tx = if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 };
                    let x = ox + pad_x + (w - pad_x * 2.0) * tx;
                    let ratio = ((d.roots as f64) / y_top).clamp(0.0, 1.0) as f32;
                    (x, plot_bottom - ratio * nh)
                })
                .collect();

            // Area fill under the curve.
            let mut ab = PathBuilder::fill();
            trace_smooth(&mut ab, &pts);
            ab.line_to(point(px(pts[pts.len() - 1].0), px(oy + h)));
            ab.line_to(point(px(pts[0].0), px(oy + h)));
            ab.close();
            if let Ok(path) = ab.build() {
                let area_fill = linear_gradient(
                    180.0,
                    linear_color_stop(ink.opacity(0.22), 0.0),
                    linear_color_stop(ink.opacity(0.0), 1.0),
                );
                window.paint_path(path, area_fill);
            }

            // 2.5px ink line with rounded caps/joins.
            let mut lb = PathBuilder::stroke(px(2.5));
            if let PathStyle::Stroke(o) = &mut lb.style {
                o.line_cap = LineCap::Round;
                o.line_join = LineJoin::Round;
            }
            trace_smooth(&mut lb, &pts);
            if let Ok(path) = lb.build() {
                window.paint_path(path, solid_background(Hsla::from(ink)));
            }
        },
    )
    .flex_1()
    .min_w(px(0.))
    .h(px(PLOT_H));

    // Y ticks, top to bottom.
    let mut yaxis = div()
        .flex()
        .flex_col()
        .flex_none()
        .items_end()
        .justify_between()
        .w(px(44.))
        .h(px(PLOT_H))
        .pr(px(8.))
        .text_size(px(11.))
        .line_height(px(12.))
        .text_color(p.ink_muted);
    for i in (0..=4).rev() {
        let tick = (y_top * (i as f64 / 4.0)).round() as i64;
        yaxis = yaxis.child(div().child(tick.to_string()));
    }

    // X labels: all 7 weekday ticks, or ~6 date ticks across 30 days.
    let labels: Vec<String> = match range {
        7 => data.iter().map(|d| d.date.format("%a").to_string()).collect(),
        _ => {
            let n = data.len();
            if n == 0 {
                vec![]
            } else {
                let mut idxs = vec![0usize];
                let mut i = 0usize;
                while i + 5 < n - 1 {
                    i += 5;
                    idxs.push(i);
                }
                if *idxs.last().unwrap() != n - 1 {
                    idxs.push(n - 1);
                }
                idxs.into_iter()
                    .map(|i| data[i].date.format("%b %-d").to_string())
                    .collect()
            }
        }
    };
    let mut xaxis = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .mt(px(6.))
        .pl(px(44.))
        .text_size(px(11.))
        .line_height(px(14.))
        .text_color(p.ink_muted);
    for l in labels {
        xaxis = xaxis.child(div().child(l));
    }

    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(12.))
        .bg(p.paper_sunken)
        .p(px(8.))
        .child(
            div()
                .flex()
                .flex_row()
                .w_full()
                .h(px(PLOT_H))
                .child(yaxis)
                .child(plot),
        )
        .child(xaxis)
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Past-year heatmap
// ---------------------------------------------------------------------------

const WEEKS: usize = 53;

struct HeatCell {
    date: NaiveDate,
    value: u64,
    future: bool,
}

fn heat_bg(p: &Palette, level: u8) -> Rgba {
    match level {
        0 => p.overlay_hover,
        1 => p.ink.opacity(0.20),
        2 => p.ink.opacity(0.35),
        3 => p.ink.opacity(0.55),
        _ => p.ink.opacity(0.80),
    }
}

fn year_section(p: &Palette, summary: &Value) -> Option<AnyElement> {
    let rows = summary.get("past_year")?.as_array()?;
    if !rows.iter().any(|r| as_u64(r, "roots") > 0) {
        return None;
    }
    let mut counts: HashMap<String, u64> = HashMap::new();
    for r in rows {
        if let Some(day) = r.get("day").and_then(Value::as_str) {
            counts.insert(day.to_string(), as_u64(r, "roots"));
        }
    }
    let today = utc_today();
    let since_sunday = today.weekday().num_days_from_sunday() as i64;
    let start = today - ChronoDuration::days(since_sunday + ((WEEKS - 1) as i64) * 7);
    let mut cells: Vec<HeatCell> = Vec::with_capacity(WEEKS * 7);
    for i in 0..(WEEKS * 7) {
        let date = start + ChronoDuration::days(i as i64);
        let key = date.format("%Y-%m-%d").to_string();
        cells.push(HeatCell {
            date,
            value: counts.get(&key).copied().unwrap_or(0),
            future: date > today,
        });
    }
    let max = cells.iter().map(|c| c.value).max().unwrap_or(0);
    let level = |v: u64| -> u8 {
        if v == 0 || max == 0 {
            0
        } else {
            (((v as f64 / max as f64) * 4.0).ceil() as u8).clamp(1, 4)
        }
    };
    let total: u64 = cells.iter().filter(|c| !c.future).map(|c| c.value).sum();
    let active_days = cells.iter().filter(|c| !c.future && c.value > 0).count() as u64;
    let busiest = cells
        .iter()
        .max_by_key(|c| c.value)
        .map(|c| (c.date, c.value))
        .unwrap_or((today, 0));

    let summary_text = if max == 0 {
        "No messages in the last 12 months.".to_string()
    } else {
        format!(
            "{} on {}. Busiest was {}, with {}.",
            plural(total, "message", "messages"),
            plural(active_days, "day", "days"),
            busiest.0.format("%B %-d"),
            commas(busiest.1)
        )
    };

    // Month labels land over the first week that starts in a new month.
    let mut months: Vec<(usize, String)> = Vec::new();
    for w in 0..WEEKS {
        let d = start + ChronoDuration::days((w * 7) as i64);
        let prev_month = if w == 0 {
            None
        } else {
            Some((start + ChronoDuration::days(((w - 1) * 7) as i64)).month())
        };
        if (w == 0 || prev_month != Some(d.month())) && !(w > WEEKS - 3 && !months.is_empty()) {
            months.push((w, d.format("%b").to_string()));
        }
    }

    // Month label row (53 equal columns).
    let mut month_row = div()
        .flex()
        .flex_row()
        .w_full()
        .gap(px(3.))
        .pb(px(6.))
        .text_size(px(10.5))
        .line_height(px(12.))
        .text_color(p.ink_faint);
    for w in 0..WEEKS {
        let label = months
            .iter()
            .find(|(col, _)| *col == w)
            .map(|(_, l)| l.clone());
        month_row = month_row.child(
            div()
                .flex()
                .min_w(px(0.))
                .flex_1()
                .when_some(label, |d, l| d.child(div().whitespace_nowrap().child(l))),
        );
    }

    // Grid: 53 columns x 7 rows, filled column by column from Sunday.
    let mut grid = div().flex().flex_row().w_full().gap(px(3.));
    for w in 0..WEEKS {
        let mut col = div().flex().flex_col().flex_1().min_w(px(0.)).gap(px(3.));
        for r in 0..7 {
            let cell = &cells[w * 7 + r];
            let color = if cell.future {
                alpha(p.ink, 0.0)
            } else {
                heat_bg(p, level(cell.value))
            };
            col = col.child(
                div()
                    .w_full()
                    .aspect_square()
                    .rounded(px(3.))
                    .bg(color),
            );
        }
        grid = grid.child(col);
    }

    let mut legend = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(6.))
        .mt(px(12.))
        .text_size(px(11.))
        .line_height(px(12.))
        .text_color(p.ink_faint)
        .child("Fewer");
    for lvl in 0..=4u8 {
        legend = legend.child(div().flex_none().size(px(10.)).rounded(px(3.)).bg(heat_bg(p, lvl)));
    }
    legend = legend.child("More");

    Some(
        usage_card(p)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_baseline()
                    .justify_between()
                    .gap(px(16.))
                    .mb(px(16.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("Past year"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.ink_muted)
                            .child(summary_text),
                    ),
            )
            .child(month_row)
            .child(grid)
            .child(legend)
            .into_any_element(),
    )
}

// ---------------------------------------------------------------------------
// Local month usage
// ---------------------------------------------------------------------------

fn section_heading(p: &Palette, title: &str, description: Option<&str>) -> Div {
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .w_full()
        .mb(px(10.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child(title.to_string()),
        );
    if let Some(desc) = description {
        col = col.child(
            div()
                .max_w(px(620.))
                .text_size(px(12.5))
                .line_height(px(19.))
                .text_color(p.ink_muted)
                .child(desc.to_string()),
        );
    }
    col
}

fn bar_list(p: &Palette, items: &[(String, u64, Option<String>)]) -> AnyElement {
    let max = items.iter().map(|(_, v, _)| *v).max().unwrap_or(1).max(1);
    let mut list = div().flex().flex_col().w_full();
    for (label, value, meta) in items {
        let ratio = (*value as f32 / max as f32).clamp(0.0, 1.0).max(0.04);
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .w_full()
                .px(px(8.))
                .py(px(6.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .w_full()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.5))
                                .text_color(p.ink)
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(12.))
                                .text_color(p.ink_muted)
                                .child(plural(*value, "reply", "replies")),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(4.))
                        .rounded_full()
                        .bg(p.paper_sunken)
                        .overflow_hidden()
                        .child(div().h_full().w(relative(ratio)).rounded_full().bg(p.ink.opacity(0.28))),
                )
                .when_some(meta.clone(), |d, m| {
                    d.child(div().text_size(px(11.)).text_color(p.ink_faint).child(m))
                }),
        );
    }
    list.into_any_element()
}

// ---------------------------------------------------------------------------
// Root render
// ---------------------------------------------------------------------------

impl Root {
    pub(crate) fn settings_usage(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut col = div()
            .flex()
            .flex_col()
            .w_full()
            .child(panel_header(
                &p,
                "Usage",
                "How much of your plan you've used, what you use it for, and what your own keys cost.",
            ));

        let mut body = div().flex().flex_col().w_full().gap(px(12.));

        if self.user.is_none() {
            let signing = self.auth_busy;
            body = body.child(notice_card(
                &p,
                IconName::LogIn,
                "Sign in to see how much of your plan you've used. Your plan usage is kept with your zWork account.".into(),
                Some((
                    if signing { "Signing in…" } else { "Sign in with Google" },
                    BtnKind::Primary,
                    NoticeAction::SignIn,
                )),
                cx,
            ));
        } else if !self.analytics_loaded {
            body = body.child(
                usage_card(&p)
                    .items_center()
                    .justify_center()
                    .py(px(32.))
                    .child(loading_row(&p, "Loading your plan…")),
            );
        } else if self.analytics_failed {
            body = body.child(notice_card(
                &p,
                IconName::TriangleAlert,
                "Your plan usage didn't load. Check your internet connection.".into(),
                Some((
                    "Try again",
                    BtnKind::Secondary,
                    NoticeAction::RetryAnalytics,
                )),
                cx,
            ));
        } else {
            let summary = &self.analytics;
            body = body.child(self.usage_plan_card(&p, summary, cx));
            body = body.child(self.usage_messages_card(&p, summary, cx));
            if let Some(year) = year_section(&p, summary) {
                body = body.child(year);
            }
        }

        col = col.child(div().mt(px(20.)).w_full().child(body));

        // Local month usage always renders below the cloud half (upstream
        // keeps it on the page even while signed out).
        col = col.child(
            div()
                .mt(px(32.))
                .w_full()
                .child(self.usage_month(&p, cx)),
        );
        col.into_any_element()
    }

    fn usage_plan_card(&self, p: &Palette, summary: &Value, cx: &mut Context<Self>) -> AnyElement {
        let tier = tier_of(self, summary);
        let is_free = tier == "free";
        let title = match tier.as_str() {
            "max" => "Max plan",
            "pro" => "Pro plan",
            _ => "Free plan",
        };
        let refills_at = summary
            .get("refills_at")
            .and_then(Value::as_str)
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
        let refill_text = match refills_at {
            Some(dt) => format!(
                "You've hit a limit. New tasks can start again {}.",
                dt.format("%A %-I:%M %p")
            ),
            None => "Limits free up bit by bit as older use drops off, so there's no single reset day. If one runs out, zWork waits until it frees up.".to_string(),
        };

        let action_label = if is_free { "Upgrade" } else { "Manage plan" };
        let action_kind = if is_free { BtnKind::Primary } else { BtnKind::Secondary };
        let action = widgets::button(
            "usage_plan_action",
            action_label,
            action_kind,
            p,
            self.billing_busy(),
            cx,
            // Upgrade goes to Stripe checkout, Manage plan to the billing portal, both in the browser.
            move |this, _w, cx| this.billing_open(is_free, cx),
        );

        let mut card = usage_card(p).child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(12.))
                .px(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w(px(0.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_height(px(18.))
                                .text_color(p.ink)
                                .child(title.to_string()),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .max_w(px(430.))
                                .text_size(px(12.5))
                                .line_height(px(20.))
                                .text_color(p.ink_muted)
                                .child(refill_text),
                        ),
                )
                .child(action),
        );

        card = card.child(
            div()
                .flex()
                .flex_row()
                .gap(px(12.))
                .mt(px(12.))
                .w_full()
                .child(self.usage_gauge_tile(
                    p,
                    "This week",
                    "Last 7 days",
                    as_num(summary, "weekly_used"),
                    as_num(summary, "weekly_limit"),
                ))
                .child(self.usage_gauge_tile(
                    p,
                    "Right now",
                    "Last 5 hours",
                    as_num(summary, "five_hour_used"),
                    as_num(summary, "five_hour_limit"),
                )),
        );

        if is_free {
            if let Some(left) = summary
                .get("free_escalations_left")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
            {
                let limit = summary
                    .get("free_escalations_limit")
                    .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
                    .unwrap_or(3);
                let left = left.max(0);
                card = card.child(
                    div()
                        .mt(px(12.))
                        .px(px(4.))
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(p.ink_muted)
                        .child(format!(
                            "Hard tasks: {} {} to the stronger model in the next 30 days, out of {}.",
                            commas(left as u64),
                            if left == 1 { "more goes" } else { "more go" },
                            limit
                        )),
                );
            }
        }
        card.into_any_element()
    }

    fn usage_gauge_tile(
        &self,
        p: &Palette,
        label: &str,
        sub: &str,
        used: f64,
        limit: f64,
    ) -> AnyElement {
        let pct = if limit > 0.0 {
            ((used / limit) * 100.0).round().clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        let status: Option<(Tone, &'static str)> = if pct >= 100.0 {
            Some((Tone::Error, "Used up"))
        } else if pct >= 80.0 {
            Some((Tone::Warning, "Almost used up"))
        } else {
            None
        };
        let arc_color = match status {
            Some((Tone::Error, _)) => p.error,
            Some((Tone::Warning, _)) => p.warning,
            _ => p.ink,
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(16.))
            .flex_1()
            .min_w(px(220.))
            .rounded(px(12.))
            .bg(p.paper_sunken)
            .px(px(16.))
            .py(px(12.))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(96.))
                    .h(px(75.))
                    .child(gauge_arc(p, pct, arc_color))
                    .child(
                        div()
                            .absolute()
                            .top(px(26.))
                            .left(px(0.))
                            .right(px(0.))
                            .flex()
                            .justify_center()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(23.))
                            .text_color(p.ink)
                            .child(format!("{}%", pct.round() as i32)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(18.))
                            .text_color(p.ink)
                            .child(label.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(p.ink_muted)
                            .child(format!("{sub}, used")),
                    )
                    .when_some(status, |d, (tone, txt)| {
                        d.child(div().mt(px(6.)).child(status_tag(p, txt, tone)))
                    }),
            )
            .into_any_element()
    }

    fn usage_messages_card(&self, p: &Palette, summary: &Value, cx: &mut Context<Self>) -> AnyElement {
        let range = if self.usage_range_days == 30 { 30u8 } else { 7u8 };
        let week_rows = summary.get("past_week").and_then(Value::as_array);
        let month_rows = summary.get("past_month").and_then(Value::as_array);
        let week = last_days(7, week_rows);
        let month = last_days(30, month_rows);
        let series: &[DayPoint] = if range == 30 { &month } else { &week };
        let total: u64 = series.iter().map(|d| d.roots).sum();
        let week_total: u64 = week.iter().map(|d| d.roots).sum();
        let prev_week_total: u64 = month.iter().skip(16).take(7).map(|d| d.roots).sum();
        let root_today = as_u64(summary, "root_requests_today");
        let root_total = as_u64(summary, "root_requests_total");

        let trend = if range == 30 {
            format!("{} today.", plural(root_today, "message", "messages"))
        } else if prev_week_total == 0 && week_total == 0 {
            "Nothing yet this week.".to_string()
        } else if prev_week_total == 0 {
            "None the week before.".to_string()
        } else if week_total == prev_week_total {
            "Same as the week before.".to_string()
        } else {
            let diff = week_total.abs_diff(prev_week_total);
            format!(
                "{} {} than the week before.",
                commas(diff),
                if week_total > prev_week_total { "more" } else { "fewer" }
            )
        };

        let segmented_el = segmented(
            "usage_messages_range",
            &[(7u8, "7 days", None), (30u8, "30 days", None)],
            &self.usage_range_days,
            p,
            cx,
            |this, v, _w, cx| {
                this.usage_range_days = v;
                cx.notify();
            },
        );

        let chart: AnyElement = if total == 0 {
            div()
                .flex()
                .items_center()
                .justify_center()
                .w_full()
                .rounded(px(12.))
                .bg(p.paper_sunken)
                .px(px(16.))
                .py(px(40.))
                .text_size(px(13.))
                .text_color(p.ink_muted)
                .child(format!("No messages in these {range} days."))
                .into_any_element()
        } else {
            trend_chart(p, series, range)
        };

        usage_card(p)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap(px(24.))
                    .px(px(4.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(px(18.))
                                    .text_color(p.ink)
                                    .child("Messages"),
                            )
                            .child(
                                div()
                                    .mt(px(4.))
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(34.))
                                            .line_height(px(34.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.ink)
                                            .child(format_count(total)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .text_color(p.ink_muted)
                                            .child(format!("in the last {range} days")),
                                    ),
                            )
                            .child(
                                div()
                                    .mt(px(8.))
                                    .text_size(px(12.5))
                                    .line_height(px(19.))
                                    .text_color(p.ink_muted)
                                    .child(format!("{trend} {} all time.", format_count(root_total))),
                            ),
                    )
                    .child(segmented_el),
            )
            .child(div().mt(px(16.)).w_full().child(chart))
            .into_any_element()
    }

    fn usage_month(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        if !self.usage_loaded {
            return div()
                .w_full()
                .py(px(16.))
                .child(loading_row(p, "Adding up this month…"))
                .into_any_element();
        }
        if self.usage_failed {
            return notice_card(
                p,
                IconName::TriangleAlert,
                "This month's replies and spending didn't load.".into(),
                Some((
                    "Try again",
                    BtnKind::Secondary,
                    NoticeAction::RetryUsage,
                )),
                cx,
            );
        }

        let usage = &self.usage;
        let spent = as_num(usage, "spent");
        let plan_covered = as_num(usage, "plan_covered");
        let limit = as_num(usage, "limit");
        let month_key = usage.get("month").and_then(Value::as_str).unwrap_or("");
        let start_date = NaiveDate::parse_from_str(&format!("{month_key}-01"), "%Y-%m-%d").ok();
        let month_name = start_date
            .map(|d| d.format("%B").to_string())
            .unwrap_or_else(|| "This month".into());
        let next_month = start_date.and_then(|d| {
            if d.month() == 12 {
                NaiveDate::from_ymd_opt(d.year() + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1)
            }
        });
        let resets = next_month
            .map(|d| d.format("%B %-d").to_string())
            .unwrap_or_default();

        let by_model = usage
            .get("by_model")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let top_chats = usage
            .get("top_chats")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let days = usage
            .get("days")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total_replies: u64 = by_model.iter().map(|m| as_u64(m, "replies")).sum();
        let unpriced = as_u64(usage, "unpriced");
        let custom_models = self
            .settings
            .get("custom_models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let own_keys = spent > 0.0
            || custom_models.iter().any(|m| {
                m.get("credential").and_then(Value::as_str) != Some("zwork_router")
            });
        let today_spent = days.last().map(|d| as_num(d, "spent")).unwrap_or(0.0);

        let mut col = div().flex().flex_col().w_full();
        let desc = if total_replies > 0 {
            Some(format!(
                "{} since {} 1, across every model you use.",
                plural(total_replies, "reply", "replies"),
                month_name
            ))
        } else {
            None
        };
        col = col.child(section_heading(
            p,
            &format!("{month_name} so far"),
            desc.as_deref(),
        ));

        if total_replies == 0 {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper)
                    .px(px(20.))
                    .py(px(24.))
                    .text_size(px(13.))
                    .text_color(p.ink_muted)
                    .text_center()
                    .child("No replies yet this month. Once you start a chat, you'll see which models and chats you use most."),
            );
        } else {
            let model_items: Vec<(String, u64, Option<String>)> = by_model
                .iter()
                .map(|m| {
                    let id = m.get("model").and_then(Value::as_str).unwrap_or("");
                    let name = if id.is_empty() {
                        "Unknown model".to_string()
                    } else if id == "__claude_code__" {
                        "Claude Code".to_string()
                    } else {
                        custom_models
                            .iter()
                            .find(|c| {
                                c.get("id").and_then(Value::as_str) == Some(id)
                                    || c.get("model_id").and_then(Value::as_str) == Some(id)
                            })
                            .and_then(|c| c.get("name").and_then(Value::as_str))
                            .map(str::to_string)
                            .unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id).to_string())
                    };
                    let cost = as_num(m, "spent");
                    let meta = if cost > 0.0 {
                        Some(format!("{} on your key", money(cost)))
                    } else {
                        None
                    };
                    (name, as_u64(m, "replies"), meta)
                })
                .collect();
            let chat_items: Vec<(String, u64, Option<String>)> = top_chats
                .iter()
                .map(|c| {
                    let title = c
                        .get("title")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            if c.get("kind").and_then(Value::as_str) == Some("automation") {
                                "Untitled task".into()
                            } else {
                                "Untitled chat".into()
                            }
                        });
                    let cost = as_num(c, "spent");
                    let meta = if cost > 0.0 {
                        Some(format!("{} on your key", money(cost)))
                    } else {
                        None
                    };
                    (title, as_u64(c, "replies"), meta)
                })
                .collect();
            let model_card = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(260.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .p(px(8.))
                .child(
                    div()
                        .px(px(8.))
                        .pt(px(8.))
                        .pb(px(4.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child("By model"),
                )
                .child(bar_list(p, &model_items));
            let chat_card = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(260.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .p(px(8.))
                .child(
                    div()
                        .px(px(8.))
                        .pt(px(8.))
                        .pb(px(4.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child("Busiest chats and tasks"),
                )
                .child(bar_list(p, &chat_items));
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(12.))
                    .w_full()
                    .child(model_card)
                    .child(chat_card),
            );
        }

        // Spending on your own keys.
        let spend_desc = if own_keys {
            format!("What replies on your own keys cost in {month_name}, at each provider's list price. Your provider's bill has the final figure.")
        } else {
            "Nothing here is billed to you: your models run on a plan you already pay for. If you add a model with your own key, what it costs shows up here.".to_string()
        };
        let share = if limit > 0.0 { spent / limit } else { 0.0 };
        let limit_status = if limit <= 0.0 {
            None
        } else if share >= 1.0 {
            Some((Tone::Error, "Limit reached"))
        } else if share >= 0.8 {
            Some((Tone::Warning, "Almost at your limit"))
        } else {
            None
        };

        let mut spend_header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(px(24.))
            .px(px(4.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(34.))
                                    .line_height(px(34.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(money(spent)),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(p.ink_muted)
                                    .child(if limit > 0.0 {
                                        format!("of your {} limit", money(limit))
                                    } else {
                                        "this month".into()
                                    }),
                            )
                            .when_some(limit_status, |d, (tone, txt)| {
                                d.child(status_tag(p, txt, tone))
                            }),
                    )
                    .child(
                        div()
                            .mt(px(8.))
                            .text_size(px(12.5))
                            .text_color(p.ink_muted)
                            .child(if resets.is_empty() {
                                String::new()
                            } else {
                                format!("Starts again from $0 on {resets}.")
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(32.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(12.)).text_color(p.ink_muted).child("Today"))
                            .child(
                                div()
                                    .mt(px(2.))
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(money(today_spent)),
                            ),
                    )
                    .when(plan_covered > 0.0, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(12.)).text_color(p.ink_muted).child("Covered by your plan"))
                                .child(
                                    div()
                                        .mt(px(2.))
                                        .text_size(px(18.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.ink)
                                        .child(money(plan_covered)),
                                ),
                        )
                    }),
            );

        if limit > 0.0 {
            let pct = ((share * 100.0).clamp(0.0, 100.0)) as f32;
            let ratio = (pct / 100.0).max(if spent > 0.0 { 0.03 } else { 0.0 });
            let bar_color = match limit_status {
                Some((Tone::Error, _)) => p.error,
                Some((Tone::Warning, _)) => p.warning,
                _ => p.ink,
            };
            spend_header = spend_header.child(
                div()
                    .w_full()
                    .mt(px(16.))
                    .mx(px(4.))
                    .h(px(6.))
                    .rounded_full()
                    .bg(p.ink.opacity(0.07))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(bar_color)
                            .with_animation(
                                "usage_plan_spend_bar",
                                Animation::new(Duration::from_millis(300)).with_easing(ease_smooth),
                                move |el, d| el.w(relative(ratio * d)),
                            ),
                    ),
            );
        }

        col = col.child(
            div()
                .mt(px(32.))
                .w_full()
                .child(section_heading(p, "Spending on your own keys", Some(&spend_desc)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .rounded(px(16.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.paper)
                        .p(px(16.))
                        .child(spend_header),
                ),
        );

        if unpriced > 0 {
            col = col.child(
                div()
                    .mt(px(12.))
                    .px(px(4.))
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .child(format!(
                        "{} used a model with no published price, so {} not in these totals.",
                        plural(unpriced, "reply", "replies"),
                        if unpriced == 1 { "it isn't" } else { "they aren't" }
                    )),
            );
        }

        col.into_any_element()
    }
}
