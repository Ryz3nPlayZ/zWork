//! Draws a Home widget written in OpenUI Lang (`crate::genui`) with zWork's own
//! parts, from the React `SpecWidget` (`today/GenUI.tsx`). What doesn't parse
//! or isn't in the library is left out, not shown as an error.

use super::*;
use crate::genui::{self, V};
use crate::ui::page::Kind;
use crate::ui_blocks::ChartType;

/// Deeper than this draws nothing; `genui` already caps what it reads.
const MAX_DRAW_DEPTH: usize = 32;

/// A table or chart needs the full width of Home, not half.
pub(super) fn is_wide(v: &V) -> bool {
    match v {
        V::List(l) => l.iter().any(is_wide),
        V::Call { name, args } => matches!(name.as_str(), "Table" | "BarChart" | "LineChart") || args.iter().any(is_wide),
        _ => false,
    }
}

impl Root {
    /// The widget's body; `id` keeps its buttons apart from other widgets'.
    pub(super) fn render_spec_widget(&self, id: &str, root: &V, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        match self.spec_node(root, &format!("genui_{id}"), 0, window, cx) {
            Some(body) => body,
            None => div()
                .text_size(px(12.5))
                .text_color(p.ink_soft)
                .child("This widget has nothing to show yet. Ask zWork to change it.")
                .into_any_element(),
        }
    }

    fn spec_children(&self, v: &V, key: &str, depth: usize, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        v.list()
            .iter()
            .enumerate()
            .filter_map(|(i, x)| self.spec_node(x, &format!("{key}_{i}"), depth + 1, window, cx))
            .collect()
    }

    fn spec_node(&self, v: &V, key: &str, depth: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if depth > MAX_DRAW_DEPTH {
            return None;
        }
        let p = self.palette;
        let text = |t: String, size: f32, color: Rgba| div().min_w(px(0.)).text_size(px(size)).text_color(color).child(t);
        let el = match v {
            V::List(_) => div().flex().flex_col().gap(px(12.)).children(self.spec_children(v, key, depth, window, cx)).into_any_element(),
            V::Str(_) | V::Num(_) => text(v.text(), 13., p.ink).into_any_element(),
            V::Call { name, .. } => match name.as_str() {
                "Stack" => {
                    let kids = self.spec_children(v.prop("children"), key, depth, window, cx);
                    let row = v.prop("direction") == &V::Str("row".into());
                    let d = div().flex().min_w(px(0.)).w_full();
                    if row { d.flex_row().flex_wrap().gap_x(px(24.)).gap_y(px(12.)) } else { d.flex_col().gap(px(12.)) }
                        .children(kids)
                        .into_any_element()
                }
                "Header" => {
                    let sub = v.prop("subtitle").text();
                    div()
                        .min_w(px(0.))
                        .child(text(v.prop("title").text(), 14., p.ink).font_weight(FontWeight::SEMIBOLD))
                        .when(!sub.is_empty(), |d| d.child(text(sub, 12., p.ink_soft).mt(px(2.))))
                        .into_any_element()
                }
                "Metric" => {
                    let change = v.prop("change").text();
                    let up = change.starts_with('+');
                    let down = change.starts_with(['-', '−']);
                    // A widget can't say whether up is good ("Books left −1" is progress), so the arrow stays neutral.
                    let tone = p.ink_soft;
                    div()
                        .min_w(px(0.))
                        .child(text(v.prop("label").text(), 12., p.ink_soft).truncate())
                        .child(text(v.prop("value").text(), 28., p.ink).mt(px(4.)).font_weight(FontWeight::SEMIBOLD).line_height(px(30.)).truncate())
                        .when(!change.is_empty(), |d| {
                            // The sign stays in the text, so colour isn't the only cue.
                            let arrow = (up || down).then(|| widgets::icon(if up { IconName::ArrowUpRight } else { IconName::ArrowDownRight }, tone, 14.));
                            d.child(div().mt(px(6.)).flex().items_center().gap(px(4.)).text_size(px(12.)).text_color(p.ink_soft).children(arrow).child(change))
                        })
                        .into_any_element()
                }
                "Text" => {
                    let muted = v.prop("tone") == &V::Str("muted".into());
                    text(v.prop("text").text(), if muted { 12.5 } else { 13. }, if muted { p.ink_soft } else { p.ink }).line_height(px(20.)).into_any_element()
                }
                "List" => {
                    let mut list = div().flex().flex_col().w_full();
                    for (i, item) in v.prop("items").list().iter().enumerate() {
                        if let Some(el) = self.spec_node(item, &format!("{key}_{i}"), depth + 1, window, cx) {
                            list = list.child(div().w_full().when(i > 0, |d| d.border_t_1().border_color(p.line_soft)).child(el));
                        }
                    }
                    list.into_any_element()
                }
                "Item" => {
                    let (detail, meta) = (v.prop("detail").text(), v.prop("meta").text());
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(12.))
                        .py(px(6.))
                        .w_full()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(text(v.prop("title").text(), 13., p.ink).truncate())
                                .when(!detail.is_empty(), |d| d.child(text(detail, 12., p.ink_soft).truncate())),
                        )
                        .when(!meta.is_empty(), |d| d.child(div().flex_none().text_size(px(12.)).text_color(p.ink_soft).child(meta)))
                        .into_any_element()
                }
                "Table" => {
                    let columns: Vec<String> = v.prop("columns").list().iter().map(V::text).collect();
                    let rows: Vec<Vec<String>> = v.prop("rows").list().iter().map(|r| r.list().iter().map(V::text).collect()).collect();
                    if columns.is_empty() && rows.is_empty() {
                        return None;
                    }
                    crate::ui::markdown_view::render_table(columns, rows, &p, key, window, cx)
                }
                "BarChart" | "LineChart" => {
                    let kind = if name == "BarChart" { ChartType::Bar } else { ChartType::Line };
                    let spec = genui::chart(kind, v.prop("labels"), v.prop("series"))?;
                    let names = spec.series.clone();
                    crate::ui::ui_blocks_view::render_plot(&spec, names, &p).into_any_element()
                }
                "Progress" => {
                    let value = v.prop("value").num().unwrap_or(0.);
                    let max = v.prop("max").num();
                    let top = max.unwrap_or(100.);
                    let pct = if top > 0. { (value / top * 100.).clamp(0., 100.) } else { 0. };
                    let side = match max {
                        None => format!("{}%", pct.round()),
                        Some(m) => format!("{} of {}", crate::ui_blocks::format_value(value, None), crate::ui_blocks::format_value(m, None)),
                    };
                    div()
                        .w_full()
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .justify_between()
                                .gap(px(12.))
                                .text_size(px(12.5))
                                .child(div().min_w(px(0.)).truncate().text_color(p.ink).child(v.prop("label").text()))
                                .child(div().flex_none().text_color(p.ink_soft).child(side)),
                        )
                        .child(
                            div()
                                .mt(px(6.))
                                .h(px(6.))
                                .w_full()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(p.ink.opacity(0.1))
                                .child(div().h_full().rounded_full().bg(p.ink_soft).w(relative(pct as f32 / 100.))),
                        )
                        .into_any_element()
                }
                "Tag" => div()
                    .flex_none()
                    .px(px(8.))
                    .py(px(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.line)
                    .text_size(px(12.))
                    .text_color(p.ink_soft)
                    .child(v.prop("text").text())
                    .into_any_element(),
                "Buttons" => {
                    let mut row = div().flex().flex_wrap().gap(px(8.));
                    for (i, b) in v.prop("buttons").list().iter().enumerate() {
                        if b.call_name() != Some("Button") {
                            continue;
                        }
                        let label = b.prop("label").text();
                        if label.is_empty() {
                            continue;
                        }
                        let action = b.prop("action").clone();
                        row = row.child(page::button(format!("{key}_{i}"), label, Kind::Secondary).small().on(&p, window, cx, move |this, w, cx| {
                            this.run_widget_action(&action, w, cx);
                        }));
                    }
                    row.into_any_element()
                }
                "Separator" => div().w_full().h(px(1.)).bg(p.line).into_any_element(),
                _ => return None, // Series, Item outside a List, Button outside Buttons, unknown names
            },
            _ => return None,
        };
        Some(el)
    }

    /// `@ToAssistant("…")` asks zWork in a new chat; `@OpenUrl("…")` opens a web page. Nothing else runs.
    fn run_widget_action(&mut self, action: &V, window: &mut Window, cx: &mut Context<Self>) {
        let V::Call { name, args } = action else { return };
        let arg = args.first().map(V::text).unwrap_or_default();
        match name.as_str() {
            "@ToAssistant" if !arg.trim().is_empty() => {
                    self.ask_now(&arg, window, cx);
                }
            "@OpenUrl" if arg.get(..8).is_some_and(|h| h.eq_ignore_ascii_case("https://")) || arg.get(..7).is_some_and(|h| h.eq_ignore_ascii_case("http://")) => {
                let _ = crate::open::open_url(&arg);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn tables_and_charts_take_the_full_width() {
        let wide = genui::resolve(&genui::parse("root = Stack([a])\na = Stack([Table([\"x\"], [[1]])])"));
        assert!(is_wide(&wide));
        let narrow = genui::resolve(&genui::parse("root = Stack([Metric(\"Days\", 11), Progress(\"Done\", 3, 5)])"));
        assert!(!is_wide(&narrow));
    }
}
