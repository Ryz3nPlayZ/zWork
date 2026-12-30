//! Draws ```ui and ```chart blocks (parsed in `crate::ui_blocks`) the way the
//! React app's `UiBlock.tsx` and `ChartBlock.tsx` do, with theme colours.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Root;
use crate::files::{FilesState, Pic};
use crate::theme::Palette;
use crate::ui::widgets::{self, BtnKind};
use crate::ui_blocks::{format_tick, format_value, nice_ticks, series_label, ChartSpec, ChartType, Pick, UiPart};

thread_local! {
    /// Whether choices in the message being rendered can be tapped: only the newest
    /// finished reply's, so an old pick can't be sent into the chat mid-reply.
    static CHOICES_LIVE: Cell<bool> = const { Cell::new(false) };
    /// The pictures loaded so far, for the message being rendered.
    static PICTURES: RefCell<FilesState> = RefCell::default();
}

pub fn set_pictures(files: FilesState) {
    PICTURES.set(files);
}

pub fn set_choices_live(live: bool) {
    CHOICES_LIVE.with(|c| c.set(live));
}

fn raised_box(p: &Palette, radius: f32) -> Div {
    div().rounded(px(radius)).border_1().border_color(p.line).bg(p.paper_raised)
}

/// The parts of a ```ui block, stacked 8px apart. `table` renders a GFM table from markdown cells.
/// `fold_in`: the block is still streaming, so each part fades in as it arrives (UiBlock.tsx).
pub fn render_ui_parts(
    parts: Vec<UiPart>,
    p: &Palette,
    path: &str,
    last: bool,
    fold_in: bool,
    mut table: impl FnMut(Vec<String>, Vec<Vec<String>>, usize, &mut Context<Root>) -> AnyElement,
    cx: &mut Context<Root>,
) -> AnyElement {
    let live = CHOICES_LIVE.with(Cell::get);
    let safe: String = path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let mut col = div().flex().flex_col().w_full().gap(px(8.)).my(px(12.)).when(last, |d| d.mb(px(0.)));
    for (pi, part) in parts.into_iter().enumerate() {
        let el = match part {
            UiPart::Card { title, text } => raised_box(p, 16.)
                .px(px(16.))
                .py(px(12.))
                .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(title))
                .when_some(text, |d, t| {
                    d.child(div().mt(px(4.)).text_size(px(13.)).line_height(px(21.)).text_color(p.ink_soft).child(t))
                })
                .into_any_element(),
            UiPart::Picks(items) => picks(items, p, &format!("{safe}_{pi}"), cx),
            UiPart::Stats(items) => {
                let mut row = div().flex().flex_row().flex_wrap().gap(px(8.)).w_full();
                for s in items {
                    row = row.child(
                        raised_box(p, 12.)
                            .flex_1()
                            .min_w(px(144.))
                            .px(px(12.))
                            .py(px(10.))
                            .child(div().text_size(px(12.)).text_color(p.ink_muted).truncate().child(s.label))
                            .child(
                                div()
                                    .mt(px(2.))
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .truncate()
                                    .child(s.value),
                            )
                            .when_some(s.note, |d, n| d.child(div().mt(px(2.)).text_size(px(12.)).text_color(p.ink_muted).child(n))),
                    );
                }
                row.into_any_element()
            }
            UiPart::Table { columns, rows } => table(columns, rows, pi, cx),
            UiPart::List(items) => {
                let mut list = raised_box(p, 12.).flex().flex_col().w_full().overflow_hidden();
                for (i, it) in items.into_iter().enumerate() {
                    list = list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .justify_between()
                            .gap(px(12.))
                            .px(px(12.))
                            .py(px(8.))
                            .text_size(px(13.))
                            .when(i > 0, |d| d.border_t_1().border_color(p.line_soft))
                            .child(div().min_w(px(0.)).text_color(p.ink).child(it.text))
                            .when_some(it.note, |d, n| {
                                d.child(div().flex_none().text_size(px(12.)).text_color(p.ink_muted).child(n))
                            }),
                    );
                }
                list.into_any_element()
            }
            UiPart::Choices(items) => {
                let mut row = div().flex().flex_row().flex_wrap().gap(px(8.));
                for (i, text) in items.into_iter().enumerate() {
                    let send = text.clone();
                    // Buttons don't wrap: show a long choice shortened, but send it whole.
                    let label = if text.chars().count() > 60 {
                        format!("{}…", text.chars().take(59).collect::<String>())
                    } else {
                        text.to_string()
                    };
                    row = row.child(widgets::button(
                        SharedString::from(format!("ui_choice_{safe}_{pi}_{i}")),
                        label,
                        BtnKind::Secondary,
                        p,
                        !live,
                        cx,
                        move |root, window, cx| {
                            // Tapping a choice sends it as the person's next message, the same as typing it.
                            if !root.active_chat_streaming() {
                                root.send_keeping_draft(&send, window, cx);
                            }
                        },
                    ));
                }
                row.into_any_element()
            }
        };
        col = col.child(if fold_in {
            div()
                .w_full()
                .child(el)
                .with_animation(
                    SharedString::from(format!("ui_fold_{safe}_{pi}")),
                    Animation::new(Duration::from_millis(300)).with_easing(crate::ui::motion::ease_smooth),
                    |d, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
                )
                .into_any_element()
        } else {
            el
        });
    }
    col.into_any_element()
}

/// Cards side by side for places, products and people; more than fit scroll sideways.
fn picks(items: Vec<Pick>, p: &Palette, id: &str, cx: &mut Context<Root>) -> AnyElement {
    let have = PICTURES.with_borrow(Clone::clone);
    let pic = |c: &Pick| c.url.as_deref().and_then(|u| have.pic(u));
    let missing: Vec<String> = items.iter().filter_map(|c| c.url.clone()).filter(|u| have.pic(u).is_none()).collect();
    if !missing.is_empty() {
        cx.spawn(async move |this, cx| this.update(cx, |root, cx| root.fetch_pictures(&missing, cx))).detach();
    }
    // Many sites share no picture. Unless one of these does, the row goes without instead of showing empty frames.
    let framed = items.iter().any(|c| c.url.is_some() && !matches!(pic(c), Some(Pic::Failed)));
    let mut row = div().flex().flex_row().gap(px(8.));
    for (i, c) in items.into_iter().enumerate() {
        let shown = pic(&c);
        let frame = framed.then(|| {
            let frame = div().flex().flex_none().items_center().justify_center().w_full().h(px(141.)).rounded_t(px(15.)).overflow_hidden().bg(crate::ui::chat::with_alpha(p.ink, 0.05));
            match shown {
                Some(Pic::Ready(file)) => frame.child(img(file).size_full().rounded_t(px(15.)).object_fit(ObjectFit::Cover)),
                None | Some(Pic::Loading) if c.url.is_some() => frame,
                _ => frame.child(widgets::icon(IconName::Image, p.ink_faint, 20.)),
            }
        });
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(4.))
            .px(px(12.))
            .py(px(10.))
            .child(div().line_clamp(2).text_ellipsis().text_size(px(13.5)).line_height(px(18.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(c.title.clone()))
            .when_some(c.meta, |d, m| d.child(div().text_size(px(12.)).text_color(p.ink_muted).child(m)))
            .when_some(c.text, |d, t| d.child(div().line_clamp(4).text_ellipsis().text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_soft).child(t)))
            .when(!c.tags.is_empty(), |d| {
                d.child(div().flex_1()).child(div().flex().flex_row().flex_wrap().gap(px(4.)).pt(px(4.)).children(
                    c.tags.into_iter().map(|t| {
                        div().rounded(px(6.)).bg(crate::ui::chat::with_alpha(p.ink, 0.05)).px(px(6.)).py(px(2.)).text_size(px(11.5)).text_color(p.ink_soft).child(t)
                    }),
                ))
            });
        let look = |d: Stateful<Div>| d.flex().flex_col().flex_none().w(px(190.)).rounded(px(16.)).border_1().border_color(p.line).bg(p.paper_raised).children(frame).child(words);
        let el_id = SharedString::from(format!("ui_pick_{id}_{i}"));
        row = row.child(match c.url {
            Some(url) => {
                let strong = p.line_strong;
                let card = crate::ui::page::clickable(el_id, c.title, p, cx, move |root, _, cx| {
                    if let Err(why) = crate::open::open_url(&url) {
                        root.toast(why);
                        cx.notify();
                    }
                });
                crate::ui::page::done(look(card).hover(move |s| s.border_color(strong)))
            }
            None => look(div().id(el_id)).into_any_element(),
        });
    }
    div().id(SharedString::from(format!("ui_picks_{id}"))).w_full().overflow_x_scroll().child(row).into_any_element()
}

fn series_color(i: usize, n: usize, p: &Palette) -> Rgba {
    // One series is drawn in ink; colour only starts when there is something to tell apart.
    if n == 1 {
        return p.ink;
    }
    [p.chart_1, p.chart_2, p.chart_3, p.chart_4, p.chart_5][i % 5]
}

fn swatch(c: Rgba) -> Div {
    div().flex_none().size(px(8.)).rounded_full().bg(c)
}

/// A ```chart block: bars as divs; lines, areas and donuts painted on a canvas.
pub fn render_chart(spec: &ChartSpec, p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w_full()
        .my(px(12.))
        .rounded(px(16.))
        .border_1()
        .border_color(p.line)
        .px(px(16.))
        .pt(px(10.))
        .pb(px(16.))
        .when_some(spec.title.clone(), |d, t| {
            d.child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(t))
        })
        .child(render_plot(spec, spec.series.iter().map(|s| series_label(s)).collect(), p))
        .into_any_element()
}

/// The legend and plot of a chart, with no frame, for a chart inside a card of its own.
/// `names` are the series as the legend shows them.
pub fn render_plot(spec: &ChartSpec, names: Vec<String>, p: &Palette) -> Div {
    let plot = match spec.kind {
        ChartType::Bar => bar_plot(spec, p),
        ChartType::Line | ChartType::Area => line_plot(spec, p),
        ChartType::Donut => donut_plot(spec, p),
    };
    let ns = names.len();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w_full()
        .when(ns > 1 && spec.kind != ChartType::Donut, |d| {
            let mut legend = div().flex().flex_row().flex_wrap().gap(px(16.)).text_size(px(12.)).text_color(p.ink_muted);
            for (i, n) in names.iter().enumerate() {
                legend = legend.child(div().flex().items_center().gap(px(6.)).child(swatch(series_color(i, ns, p))).child(n.clone()));
            }
            d.child(legend)
        })
        .child(plot)
}

/// Horizontal bars: label, bar from the zero line, full value. Negative values grow left.
fn bar_plot(spec: &ChartSpec, p: &Palette) -> AnyElement {
    let ns = spec.series.len();
    let all = spec.values.iter().flatten().flatten().copied();
    let lo = all.clone().fold(0.0f64, f64::min);
    let hi = all.fold(0.0f64, f64::max);
    let range = if hi > lo { hi - lo } else { 1.0 };
    let zero = (-lo / range) as f32;
    let line_h = 16.0;
    let mut col = div().flex().flex_col().gap(px(6.)).w_full();
    for (label, row) in spec.labels.iter().zip(&spec.values) {
        let mut track = div().relative().flex_1().min_w(px(0.)).h(px(line_h * ns as f32));
        if lo < 0.0 {
            track = track.child(div().absolute().top_0().bottom_0().left(relative(zero)).w(px(1.)).bg(p.line_strong));
        }
        let mut vals = div().flex().flex_col().flex_none().min_w(px(56.)).items_end();
        for (si, v) in row.iter().enumerate() {
            let text = v.map_or("–".to_string(), |v| format_value(v, spec.unit.as_deref()));
            vals = vals.child(div().h(px(line_h)).text_size(px(12.)).line_height(px(line_h)).text_color(p.ink).child(text));
            let Some(v) = *v else { continue };
            let left = zero + (v.min(0.0) / range) as f32;
            track = track.child(
                div()
                    .absolute()
                    .top(px(si as f32 * line_h + 3.))
                    .h(px(line_h - 6.))
                    .left(relative(left))
                    .w(relative((v.abs() / range) as f32))
                    .min_w(px(2.))
                    .rounded(px(3.))
                    .bg(series_color(si, ns, p)),
            );
        }
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(10.))
                .w_full()
                .child(
                    div()
                        .flex_none()
                        .w(px(112.))
                        .text_size(px(12.))
                        .line_height(px(line_h))
                        .text_color(p.ink_soft)
                        .truncate()
                        .child(label.clone()),
                )
                .child(track)
                .child(vals),
        );
    }
    col.into_any_element()
}

/// Lines (or filled areas) over round-number gridlines; nulls are skipped and the line joins across them.
fn line_plot(spec: &ChartSpec, p: &Palette) -> AnyElement {
    let ns = spec.series.len();
    let nums: Vec<f64> = spec.values.iter().flatten().flatten().copied().collect();
    let lo = nums.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let area = spec.kind == ChartType::Area;
    let ticks = nice_ticks(lo, hi, area);
    let (t0, t1) = (ticks[0], *ticks.last().unwrap_or(&ticks[0]));
    let span = if t1 > t0 { t1 - t0 } else { 1.0 };
    let frac = move |v: f64| (1.0 - (v - t0) / span) as f32; // 0 = top
    let plot_h = 180.0;

    let mut axis = div().relative().flex_none().w(px(48.)).h(px(plot_h));
    let mut grid = div().relative().flex_1().min_w(px(0.)).h(px(plot_h));
    for t in &ticks {
        let y = frac(*t);
        axis = axis.child(
            div()
                .absolute()
                .right(px(6.))
                .top(px(y * plot_h - 7.))
                .text_size(px(11.))
                .line_height(px(14.))
                .text_color(p.ink_muted)
                .child(format_tick(*t, spec.unit.as_deref())),
        );
        grid = grid.child(div().absolute().left_0().right_0().top(relative(y)).h(px(1.)).bg(p.line_soft));
    }
    let n = spec.values.len();
    let series: Vec<(Hsla, Vec<(f32, f32)>)> = (0..ns)
        .map(|si| {
            let pts = spec
                .values
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r[si].map(|v| (if n > 1 { i as f32 / (n - 1) as f32 } else { 0.5 }, frac(v))))
                .collect();
            (Hsla::from(series_color(si, ns, p)), pts)
        })
        .collect();
    let base = frac(0.0f64.clamp(t0, t1));
    let fill_alpha = if ns == 1 { 0.22 } else { 0.16 };
    grid = grid.child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let at = |(x, y): (f32, f32)| point(px(ox + x * w), px(oy + y * h));
                for (color, pts) in &series {
                    if area && pts.len() > 1 {
                        let mut poly: Vec<Point<Pixels>> = pts.iter().map(|q| at(*q)).collect();
                        poly.push(at((pts[pts.len() - 1].0, base)));
                        poly.push(at((pts[0].0, base)));
                        let mut b = PathBuilder::fill();
                        b.add_polygon(&poly, true);
                        if let Ok(path) = b.build() {
                            let mut c = *color;
                            c.a = fill_alpha;
                            window.paint_path(path, c);
                        }
                    }
                    if pts.len() == 1 {
                        // One point: a dot, since a line needs two.
                        let (x, y) = pts[0];
                        let mut b = PathBuilder::fill();
                        let ring: Vec<Point<Pixels>> = (0..16)
                            .map(|k| {
                                let a = k as f32 / 16.0 * std::f32::consts::TAU;
                                point(px(ox + x * w + 3.5 * a.cos()), px(oy + y * h + 3.5 * a.sin()))
                            })
                            .collect();
                        b.add_polygon(&ring, true);
                        if let Ok(path) = b.build() {
                            window.paint_path(path, *color);
                        }
                        continue;
                    }
                    let mut b = PathBuilder::stroke(px(2.));
                    if let PathStyle::Stroke(o) = &mut b.style {
                        o.line_cap = LineCap::Round;
                        o.line_join = LineJoin::Round;
                    }
                    for (i, q) in pts.iter().enumerate() {
                        if i == 0 {
                            b.move_to(at(*q));
                        } else {
                            b.line_to(at(*q));
                        }
                    }
                    if let Ok(path) = b.build() {
                        window.paint_path(path, *color);
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    );

    // First, middle and last x labels: enough to read the range without crowding.
    let mut picks: Vec<usize> = vec![0, n / 2, n.saturating_sub(1)];
    picks.dedup();
    let mut xs = div().flex().flex_row().justify_between().pl(px(48.)).text_size(px(11.)).text_color(p.ink_muted);
    for i in picks {
        xs = xs.child(div().child(spec.labels[i].clone()));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .w_full()
        .child(div().flex().flex_row().w_full().child(axis).child(grid))
        .child(xs)
        .into_any_element()
}

/// A ring of slices from 12 o'clock, clockwise, with the total in the middle and a legend beside it.
fn donut_plot(spec: &ChartSpec, p: &Palette) -> AnyElement {
    let vals: Vec<f64> = spec.values.iter().map(|r| r[0].unwrap_or(0.0)).collect();
    let total: f64 = vals.iter().sum();
    let n = vals.len();
    let colors: Vec<Hsla> = (0..n).map(|i| Hsla::from(series_color(i, n, p))).collect();
    let fracs: Vec<f32> = vals.iter().map(|v| (v / total) as f32).collect();
    let size = 168.0;
    let ring = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            let (cx0, cy0) = (f32::from(bounds.origin.x) + w / 2.0, f32::from(bounds.origin.y) + w / 2.0);
            let r_out = w / 2.0;
            let r_in = r_out * 0.62;
            let mid = (r_out + r_in) / 2.0;
            let gap = if fracs.len() > 1 { 0.012 } else { 0.0 }; // turns between slices
            let mut start = 0.0f32;
            for (f, color) in fracs.iter().zip(&colors) {
                let (a0, a1) = (start + gap / 2.0, start + f - gap / 2.0);
                start += f;
                if a1 <= a0 {
                    continue;
                }
                let mut b = PathBuilder::stroke(px(r_out - r_in));
                let steps = ((a1 - a0) * 120.0).ceil().max(2.0) as usize;
                for k in 0..=steps {
                    let t = (a0 + (a1 - a0) * k as f32 / steps as f32) * std::f32::consts::TAU;
                    let pt = point(px(cx0 + mid * t.sin()), px(cy0 - mid * t.cos()));
                    if k == 0 {
                        b.move_to(pt);
                    } else {
                        b.line_to(pt);
                    }
                }
                if let Ok(path) = b.build() {
                    window.paint_path(path, *color);
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let center = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child(format_tick(total, spec.unit.as_deref())),
        )
        .child(div().text_size(px(11.)).text_color(p.ink_muted).child("total"));
    let mut legend = div().flex().flex_col().flex_1().min_w(px(160.)).gap(px(6.)).text_size(px(12.5));
    for (i, (label, v)) in spec.labels.iter().zip(&vals).enumerate() {
        legend = legend.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(swatch(series_color(i, n, p)))
                .child(div().flex_1().min_w(px(0.)).text_color(p.ink).truncate().child(label.clone()))
                .child(div().flex_none().pl(px(12.)).text_color(p.ink).child(format_value(*v, spec.unit.as_deref())))
                .child(
                    div()
                        .flex_none()
                        .w(px(36.))
                        .flex()
                        .justify_end()
                        .text_color(p.ink_muted)
                        .child(format!("{}%", (v / total * 100.0).round())),
                ),
        );
    }
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(24.))
        .w_full()
        .child(div().relative().flex_none().size(px(size)).child(ring).child(center))
        .child(legend)
        .into_any_element()
}
