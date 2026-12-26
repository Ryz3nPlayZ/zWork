//! Render markdown blocks with GPUI elements, styled to match the original
//! AssistantMarkdown component (15px body, 1.7 leading, paper-sunken code).
//!
//! Spec (Message.tsx `AssistantMarkdown` components map):
//!   p  mb-4 last:mb-0 leading-[1.7] · h1 1.2667em bold mt-5 mb-2 · h2 1.1333em semibold mt-6 mb-2 first:mt-0 ·
//!   h3 1em semibold mt-5 mb-1.5 first:mt-0 · ul/ol mb-4 list-disc/decimal space-y-1.5 pl-5 marker ink-faint ·
//!   task items → read-only accent checkbox · nested lists recurse inside the item ·
//!   blockquote border-l-2 pl-3 italic ink-muted · images → placeholder chip with alt text ·
//!   inline code bg-paper-sunken mono · pre rounded-xl border-line bg-paper-sunken (header: language + Copy) ·
//!   table 0.8667em · hr border-line my-4 · links underline.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Root;
use crate::markdown::{open_fence, parse_markdown, Inline, ListItem, MdBlock};
use crate::theme::Palette;
use crate::ui::selectable_text::SelectableRichText;
use crate::ui::ui_blocks_view::{render_chart, render_ui_parts};
use crate::ui::widgets;

/// Size of reply text: 15 unless a chat is drawn in the person's own size.
pub fn body_px() -> f32 {
    REPLY_STYLE.get().1
}

fn body_line_px() -> f32 {
    body_px() * 1.7
}

pub fn reply_font() -> &'static str {
    REPLY_STYLE.get().0
}

/// Runs `f` with replies set in this font and size (Settings, Appearance).
pub fn with_reply_style<R>(font: &'static str, size: f32, f: impl FnOnce() -> R) -> R {
    let prev = REPLY_STYLE.replace((font, size));
    let out = f();
    REPLY_STYLE.set(prev);
    out
}

thread_local! {
    static REPLY_STYLE: std::cell::Cell<(&'static str, f32)> = const { std::cell::Cell::new(("Inter", 15.0)) };
    /// Parsed-block cache: streaming re-renders the whole thread on every token, so
    /// settled replies must not re-parse their markdown each frame.
    static MD_CACHE: RefCell<HashMap<String, Vec<MdBlock>>> = RefCell::new(HashMap::new());
    /// Scene-scoped @mention names for the markdown currently being rendered.
    /// `with_mentions` sets these around a render call so inline text can
    /// highlight "@Name" tokens like Discord mention pills.
    static MENTIONS: RefCell<Vec<String>> = RefCell::new(Vec::new());
}

/// Runs `f` with a set of @mention names highlighted in rendered markdown.
pub fn with_mentions<R>(names: Vec<String>, f: impl FnOnce() -> R) -> R {
    let prev = MENTIONS.with(|m| std::mem::replace(&mut *m.borrow_mut(), names));
    let out = f();
    MENTIONS.with(|m| *m.borrow_mut() = prev);
    out
}

/// Byte ranges of `@Name` mentions in `text` using the active scene names
/// (longest names first so "Mote 2" wins over "Mote").
fn mention_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut names = MENTIONS.with(|m| m.borrow().clone());
    if names.is_empty() || !text.contains('@') {
        return Vec::new();
    }
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let lower = text.to_lowercase();
    // Byte offsets line up only when lowercasing didn't change the length
    // (always true for ASCII and emoji); skip exotic cases rather than risk a
    // misaligned run.
    if lower.len() != text.len() {
        return Vec::new();
    }
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i < text.len() {
        if text.as_bytes()[i] == b'@' {
            let mut matched: Option<usize> = None;
            for name in &names {
                let n = name.trim().to_lowercase();
                if n.is_empty() {
                    continue;
                }
                if lower[i + 1..].starts_with(&n) {
                    let end = i + 1 + n.len();
                    let boundary = lower[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_alphanumeric());
                    if boundary {
                        matched = Some(end);
                        break;
                    }
                }
            }
            if let Some(end) = matched {
                out.push((i, end));
                i = end;
                continue;
            }
        }
        i += text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    out
}

fn parse_cached(src: &str) -> Vec<MdBlock> {
    MD_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(blocks) = map.get(src) {
            return blocks.clone();
        }
        let blocks = parse_markdown(src);
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(src.to_string(), blocks.clone());
        blocks
    })
}

pub fn render_markdown(
    markdown_src: &str,
    p: &Palette,
    prefix: &str,
    copied_key: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let blocks = parse_cached(markdown_src);
    render_blocks(blocks, p, prefix, copied_key, window, cx).into_any_element()
}

/// A reply that is still arriving, drawn as markdown like the finished one (Message.tsx
/// renders markdown while it streams). A ```ui block that hasn't closed draws line by line,
/// each part folding in; an open ```chart shows a placeholder until it is whole.
pub fn render_markdown_live(
    src: &str,
    p: &Palette,
    prefix: &str,
    copied_key: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let Some((at, lang)) = open_fence(src) else {
        // Not cached: the text changes with every token.
        return render_blocks(parse_markdown(src), p, prefix, copied_key, window, cx).into_any_element();
    };
    let head = &src[..at];
    // The head doesn't change while the block streams, so it can come from the cache.
    let head_el = (!head.trim().is_empty()).then(|| render_blocks(parse_cached(head), p, prefix, copied_key, window, cx));
    let Some(code) = src[at..].split_once('\n').map(|(_, code)| code) else {
        // The fence's language is still arriving: draw nothing for it yet.
        return head_el.unwrap_or_else(|| div()).into_any_element();
    };
    let block = match lang.as_str() {
        "chart" => Some(visual_placeholder(p)),
        "ui" => {
            // The last line may be cut off mid-way; it is skipped until it arrives whole.
            let parts = crate::ui_blocks::parse_ui(code);
            let ui_path = format!("{prefix}_open");
            let cell = |t: String| vec![Inline { text: t, spans: Vec::new() }];
            (!parts.is_empty()).then(|| {
                render_ui_parts(
                    parts,
                    p,
                    &ui_path,
                    true,
                    true,
                    |columns, rows, pi, cx| {
                        let headers = columns.into_iter().map(cell).collect();
                        let rows = rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect();
                        render_block(MdBlock::Table { headers, rows }, p, &ui_path, pi, true, copied_key, window, cx)
                    },
                    cx,
                )
            })
        }
        _ => None,
    };
    let Some(block) = block else {
        // Any other code block draws as it does when finished.
        return render_blocks(parse_markdown(src), p, prefix, copied_key, window, cx).into_any_element();
    };
    // The head's last block keeps its bottom margin, as it will once the block has closed.
    div()
        .flex()
        .flex_col()
        .w_full()
        .when_some(head_el, |d, h| d.child(h.mb(px(16.))))
        .child(block)
        .into_any_element()
}

/// "Drawing the chart…" while a ```chart block streams in (Visuals.tsx `VisualPlaceholder`).
fn visual_placeholder(p: &Palette) -> AnyElement {
    div()
        .my(px(12.))
        .h(px(96.))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .rounded(px(12.))
        .border_1()
        .border_dashed()
        .border_color(p.line)
        .text_size(px(12.5))
        .text_color(p.ink_muted)
        .child(crate::ui::page::svg_spinner(p.ink_muted))
        .child("Drawing the chart…")
        .into_any_element()
}

/// Renders a list of sibling blocks; the last one drops bottom margins (p last:mb-0).
fn render_blocks(
    blocks: Vec<MdBlock>,
    p: &Palette,
    path: &str,
    copied_key: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Div {
    let total = blocks.len();
    let mut col = div().flex().flex_col().w_full();
    for (idx, block) in blocks.into_iter().enumerate() {
        let last = idx + 1 >= total;
        col = col.child(render_block(block, p, path, idx, last, copied_key, window, cx));
    }
    col
}

/// A table drawn exactly like one in a reply, from plain cell text.
pub(crate) fn render_table(headers: Vec<String>, rows: Vec<Vec<String>>, p: &Palette, path: &str, window: &mut Window, cx: &mut Context<Root>) -> AnyElement {
    let cell = |t: String| vec![Inline { text: t, spans: Vec::new() }];
    let headers = headers.into_iter().map(cell).collect();
    let rows = rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect();
    render_block(MdBlock::Table { headers, rows }, p, path, 0, true, None, window, cx)
}

fn render_block(
    block: MdBlock,
    p: &Palette,
    path: &str,
    idx: usize,
    last: bool,
    copied_key: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    match block {
        MdBlock::Heading(level, inline) => {
            // h1 text-[1.2667em] bold mt-5 mb-2 · h2 1.1333em semibold mt-6 mb-2 first:mt-0 ·
            // h3 1em semibold mt-5 mb-1.5 first:mt-0
            let (size, weight, mt, mb) = match level {
                1 => (15.0 * 1.2667, FontWeight::BOLD, 20.0, 8.0),
                2 => (15.0 * 1.1333, FontWeight::SEMIBOLD, if idx == 0 { 0.0 } else { 24.0 }, 8.0),
                3 => (15.0, FontWeight::SEMIBOLD, if idx == 0 { 0.0 } else { 20.0 }, 6.0),
                _ => (15.0, FontWeight::SEMIBOLD, if idx == 0 { 0.0 } else { 16.0 }, 6.0),
            };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(inline_element(
                    &format!("{path}_h{idx}"),
                    &inline,
                    p,
                    p.ink,
                    size,
                    size * 1.35,
                    Some(weight),
                    false,
                ))
                .into_any_element()
        }
        MdBlock::Paragraph(inline) => {
            // p mb-4 last:mb-0 leading-[1.7]
            div()
                .w_full()
                .when(!last, |d| d.mb(px(16.)))
                .child(inline_element(
                    &format!("{path}_p{idx}"),
                    &inline,
                    p,
                    p.ink,
                    body_px(),
                    body_line_px(),
                    None,
                    false,
                ))
                .into_any_element()
        }
        MdBlock::Code { lang, code } => render_code_block(lang, code, p, path, idx, copied_key, window, cx),
        MdBlock::List { ordered, start, items } => {
            render_list(ordered, start, items, p, path, idx, copied_key, window, cx).into_any_element()
        }
        MdBlock::Quote(inline) => {
            // blockquote my-2 border-l-2 border-line-strong pl-3 text-ink-muted italic
            div()
                .flex()
                .flex_col()
                .w_full()
                .border_l_2()
                .border_color(p.line_strong)
                .pl(px(12.))
                .py(px(1.))
                .mt(px(8.))
                .mb(px(if last { 8.0 } else { 16.0 }))
                .child(inline_element(
                    &format!("{path}_q{idx}"),
                    &inline,
                    p,
                    p.ink_muted,
                    body_px(),
                    body_line_px(),
                    None,
                    true,
                ))
                .into_any_element()
        }
        MdBlock::Image { alt, url } => render_image_chip(&alt, &url, p),
        MdBlock::Rule => div().w_full().h(px(1.)).bg(p.line).my(px(16.)).into_any_element(),
        MdBlock::Chart(spec) => render_chart(&spec, p),
        MdBlock::Ui(parts) => {
            let ui_path = format!("{path}_ui{idx}");
            let cell = |t: String| vec![Inline { text: t, spans: Vec::new() }];
            render_ui_parts(
                parts,
                p,
                &ui_path,
                last,
                false,
                |columns, rows, pi, cx| {
                    // Same look as a markdown table in the reply.
                    let headers = columns.into_iter().map(cell).collect();
                    let rows = rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect();
                    render_block(MdBlock::Table { headers, rows }, p, &ui_path, pi, true, copied_key, window, cx)
                },
                cx,
            )
        }
        MdBlock::Table { headers, rows } => {
            // table text-[0.8667em] at the reply's 1.7 leading (13px and 22px at the default size), in ink; th bg-ink/5 px-3 py-1.5 semibold; td px-3 py-1.5; border-line
            let cols = headers
                .len()
                .max(rows.iter().map(Vec::len).max().unwrap_or(0))
                .max(1);
            let cell_px = 12.0;
            let cell_py = 6.0;
            // Content-aware column widths: within a 366px narrow-panel budget the
            // wide text columns get the most room (so a 4-column table still fits
            // in the artifact panel), and 5+ column tables scroll horizontally
            // instead of squeezing cells to one word per line. On the wide chat
            // column the extra space is shared out by the same weights.
            let mut mins = vec![70.0f32; cols];
            let mut weights = vec![1.0f32; cols];
            for ci in 0..cols {
                let header = headers
                    .get(ci)
                    .and_then(|c| c.first())
                    .map(|i| i.text.trim().to_string())
                    .unwrap_or_default();
                let mut chars_sum = 0usize;
                let mut cells = 0usize;
                let mut numeric = 0usize;
                let mut nonempty = 0usize;
                for row in &rows {
                    let Some(text) = row.get(ci).and_then(|c| c.first()).map(|i| i.text.trim()) else { continue };
                    if text.is_empty() {
                        continue;
                    }
                    nonempty += 1;
                    cells += 1;
                    chars_sum += text.chars().count();
                    let stripped: String = text
                        .chars()
                        .filter(|c| !matches!(c, '$' | ',' | '%' | '.' | '-' | '+' | ' ' | ':' | '/'))
                        .collect();
                    if !stripped.is_empty() && stripped.chars().all(|c| c.is_ascii_digit()) {
                        numeric += 1;
                    }
                }
                let header_len = header.chars().count();
                let avg_len = if cells > 0 { (chars_sum / cells).max(header_len) } else { header_len };
                let is_index = header == "#" || header.eq_ignore_ascii_case("no.") || header.eq_ignore_ascii_case("no");
                let all_numeric = nonempty > 0 && numeric == nonempty;
                if is_index {
                    mins[ci] = 34.0;
                    weights[ci] = 0.0;
                } else if all_numeric {
                    mins[ci] = 58.0;
                    weights[ci] = 3.0;
                } else {
                    mins[ci] = 70.0;
                    weights[ci] = (avg_len as f32).clamp(4.0, 36.0) + 4.0;
                }
            }
            let target = if cols <= 4 { 366.0 } else { cols as f32 * 92.0 };
            let mins_sum: f32 = mins.iter().sum();
            let weights_sum: f32 = weights.iter().sum();
            let spare = (target - mins_sum).max(0.0);
            let min_widths: Vec<f32> = mins
                .iter()
                .zip(&weights)
                .map(|(m, w)| {
                    if weights_sum > 0.0 {
                        m + spare * w / weights_sum
                    } else {
                        *m
                    }
                })
                .collect();
            let total_min: f32 = min_widths.iter().sum();
            let cell_layout = |ci: usize| -> Div {
                let w = min_widths[ci];
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink(0.)
                    .flex_basis(px(w))
                    .flex_grow(w / 100.0)
                    .min_w(px(w))
                    .px(px(cell_px))
                    .py(px(cell_py))
            };
            let mut table = div().flex().flex_col().w_full().min_w(px(total_min));
            if !headers.is_empty() {
                let mut head = div().flex().flex_row().w_full().bg(p.overlay_hover);
                for ci in 0..cols {
                    let mut cell = cell_layout(ci);
                    if ci + 1 < cols {
                        cell = cell.border_r_1().border_color(p.line);
                    }
                    if let Some(inline) = headers.get(ci).and_then(|c| c.first()) {
                        cell = cell.child(inline_element(
                            &format!("{path}_t{idx}_h{ci}"),
                            inline,
                            p,
                            p.ink,
                            body_px() * 0.8667,
                            body_px() * 1.7,
                            Some(FontWeight::SEMIBOLD),
                            false,
                        ));
                    }
                    head = head.child(cell);
                }
                table = table.child(head);
            }
            for (ri, row) in rows.into_iter().enumerate() {
                let mut r = div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .when(!headers.is_empty() || ri > 0, |d| d.border_t_1())
                    .border_color(p.line);
                for ci in 0..cols {
                    let mut cell = cell_layout(ci);
                    if ci + 1 < cols {
                        cell = cell.border_r_1().border_color(p.line);
                    }
                    if let Some(inline) = row.get(ci).and_then(|c| c.first()) {
                        cell = cell.child(inline_element(
                            &format!("{path}_t{idx}_r{ri}_c{ci}"),
                            inline,
                            p,
                            p.ink,
                            body_px() * 0.8667,
                            body_px() * 1.7,
                            None,
                            false,
                        ));
                    }
                    r = r.child(cell);
                }
                table = table.child(r);
            }
            div()
                .id(SharedString::from(format!("md_tbl_scroll_{path}_{idx}")))
                .w_full()
                // The block above keeps its 16px; the main app's my-2 collapses into it.
                .when(!last, |d| d.mb(px(8.)))
                // Square corners, as the main app's border-collapse table has.
                .border_1()
                .border_color(p.line)
                .overflow_x_scroll()
                .child(table)
                .into_any_element()
        }
    }
}

/// Read-only task checkbox (13px rounded square; checked = accent fill + paper check).
fn task_checkbox(checked: bool, p: &Palette) -> AnyElement {
    let base = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(13.))
        .rounded(px(3.))
        .border_1();
    if checked {
        base.border_color(p.accent)
            .bg(p.accent)
            .child(widgets::icon(IconName::Check, p.paper, 10.))
            .into_any_element()
    } else {
        base.border_color(p.line_strong).bg(p.paper).into_any_element()
    }
}

fn list_marker(ordered: bool, number: usize, item: &ListItem, p: &Palette) -> AnyElement {
    if let Some(checked) = item.checked {
        // 13px box centred on the first 25.5px text line.
        return div()
            .flex()
            .flex_none()
            .justify_end()
            .w(px(18.))
            .pt(px(6.))
            .child(task_checkbox(checked, p))
            .into_any_element();
    }
    let marker = if ordered { format!("{number}.") } else { "•".to_string() };
    div()
        .flex_none()
        .w(px(18.))
        .flex()
        .justify_end()
        .text_size(px(if ordered { body_px() } else { 14.0 }))
        .line_height(px(body_line_px()))
        .text_color(p.ink_faint)
        .child(marker)
        .into_any_element()
}

/// ul/ol mb-4 space-y-1.5 list-disc/decimal pl-5 · li leading-[1.7]; nested lists recurse inside the item.
fn render_list(
    ordered: bool,
    start: Option<u64>,
    items: Vec<ListItem>,
    p: &Palette,
    path: &str,
    idx: usize,
    copied_key: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Div {
    let mut col = div().flex().flex_col().w_full().gap(px(6.)).mb(px(16.));
    let base = start.unwrap_or(1) as usize;
    for (i, item) in items.into_iter().enumerate() {
        let marker = list_marker(ordered, base + i, &item, p);
        let mut right = div().flex().flex_col().flex_1().min_w(px(0.));
        if !item.inline.is_empty() {
            right = right.child(inline_element(
                &format!("{path}_li{idx}_{i}"),
                &item.inline,
                p,
                p.ink,
                body_px(),
                body_line_px(),
                None,
                false,
            ));
        }
        let child_count = item.children.len();
        if child_count > 0 {
            let child_path = format!("{path}_l{idx}_{i}");
            let mut nested = div().flex().flex_col().w_full();
            for (ci, child) in item.children.into_iter().enumerate() {
                let child_last = ci + 1 >= child_count;
                // Nested blocks sit tighter than top-level ones.
                nested = nested.child(render_nested_block(child, p, &child_path, ci, child_last, copied_key, window, cx));
            }
            right = right.child(nested);
        }
        col = col.child(
            div()
                .flex()
                .flex_row()
                .w_full()
                .gap(px(8.))
                .items_start()
                .child(marker)
                .child(right),
        );
    }
    col
}

/// Renders a block nested inside a list item: lists/code keep their look but nested lists
/// drop their trailing 16px bottom margin so the outer item does not gain a phantom gap.
fn render_nested_block(
    block: MdBlock,
    p: &Palette,
    path: &str,
    idx: usize,
    last: bool,
    copied_key: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    match block {
        MdBlock::List { ordered, start, items } => {
            let el = render_list(ordered, start, items, p, path, idx, copied_key, window, cx);
            el.mb(px(if last { 0.0 } else { 6.0 })).into_any_element()
        }
        other => render_block(other, p, path, idx, last, copied_key, window, cx),
    }
}

/// Images are not fetched: `![alt](url)` renders as a styled, non-interactive placeholder chip
/// showing the alt text (or the URL when there is no alt) plus the target host/path.
fn render_image_chip(alt: &str, url: &str, p: &Palette) -> AnyElement {
    let title = if alt.trim().is_empty() { url.to_string() } else { alt.trim().to_string() };
    let is_remote = url.starts_with("http://") || url.starts_with("https://");
    let target = if is_remote {
        url.split("://").nth(1).unwrap_or(url).split(['?', '#']).next().unwrap_or(url).to_string()
    } else {
        url.rsplit(['/', '\\']).next().unwrap_or(url).to_string()
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .max_w(px(420.))
        .my(px(8.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_sunken)
        .child(widgets::icon(IconName::Image, p.ink_muted, 14.))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(title),
                )
                .when(!target.is_empty() && target != url.trim(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .font_family("Consolas")
                            .text_color(p.ink_faint)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(target),
                    )
                }),
        )
        .into_any_element()
}

fn render_code_block(
    lang: String,
    code: String,
    p: &Palette,
    prefix: &str,
    idx: usize,
    copied_key: Option<&str>,
    _window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let key = format!("md:{prefix}:code:{idx}");
    let copied = copied_key == Some(key.as_str());
    let safe_prefix: String = prefix.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let copy_id: SharedString = format!("{safe_prefix}_copy_{idx}").into();
    let scroll_id: SharedString = format!("{safe_prefix}_code_scroll_{idx}").into();
    let code_for_copy = code.clone();
    let key_for_click = key.clone();
    let header_label = if lang.trim().is_empty() {
        "CODE".to_string()
    } else {
        lang.trim().to_uppercase()
    };

    let copy_icon = if copied {
        widgets::icon(IconName::Check, p.success, 14.)
    } else {
        widgets::icon(IconName::Copy, p.ink_muted, 14.)
    };
    let copy_btn = div()
        .id(copy_id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .p(px(4.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(p.ink_muted)
        .active(move |s| s.opacity(0.7))
        .hover(move |s| s.bg(p.paper).text_color(p.ink))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(code_for_copy.clone()));
            this.copy_feedback(&key_for_click, cx);
        }))
        .child(copy_icon);

    div()
        .flex()
        .flex_col()
        .w_full()
        .my(px(8.))
        .rounded(px(12.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_sunken)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .px(px(12.))
                .py(px(4.))
                .bg(p.paper_sunken)
                .border_b_1()
                .border_color(p.line)
                .child(
                    div()
                        .text_size(px(11.))
                        .font_family("Consolas")
                        .text_color(p.ink_faint)
                        .child(header_label),
                )
                .child(copy_btn),
        )
        .child(
            div().id(scroll_id).w_full().overflow_x_scroll().px(px(16.)).py(px(12.)).child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_family("Consolas")
                    .text_color(p.ink_soft)
                    .whitespace_nowrap()
                    .child({
                        let text = SelectableRichText::new(ElementId::Name(format!("chat_sel_code_{safe_prefix}_{idx}").into()), code.clone());
                        match code_runs(&code, &lang, p) {
                            Some(runs) => text.with_runs(runs),
                            None => text,
                        }
                    }),
            ),
        )
        .into_any_element()
}

/// Colours for a code block, line by line with the artifact panel's highlighter.
/// shortcut: blocks over 20 KB stay plain, since this runs on every frame; cache the runs if long code needs colour.
fn code_runs(code: &str, lang: &str, p: &Palette) -> Option<Vec<TextRun>> {
    if code.len() > 20_000 || !crate::ui::artifact::highlights(lang) {
        return None;
    }
    let mut runs = Vec::new();
    let mut lines = code.split('\n').peekable();
    while let Some(line) = lines.next() {
        runs.extend(crate::ui::artifact::highlight_line(line, lang, p));
        if lines.peek().is_some() {
            let mut nl = runs.last().cloned().unwrap_or_else(|| TextRun { len: 0, font: font("Consolas"), color: p.ink_soft.into(), background_color: None, underline: None, strikethrough: None });
            nl.len = 1;
            nl.background_color = None;
            nl.underline = None;
            nl.strikethrough = None;
            runs.push(nl);
        }
    }
    // The runs must cover the text exactly, or the text draws without them.
    (runs.iter().map(|r| r.len).sum::<usize>() == code.len()).then_some(runs)
}

/// Builds rich text runs covering the whole inline text so each span can carry its
/// own font family (inline code → Consolas), weight, slant, color, background,
/// underline (links) and strikethrough.
fn inline_runs(inline: &Inline, p: &Palette, color: Hsla, weight: FontWeight, base_italic: bool) -> Vec<TextRun> {
    let text = &inline.text;
    let total = text.len();
    let mut runs: Vec<TextRun> = Vec::new();
    let mut pos = 0usize;
    // @mention highlight colours (Discord-style tinted pill behind @Name).
    // From the scheme's info blue, so every colour scheme gets its own.
    let mention_fg: Hsla = p.info_text().into();
    let mention_bg: Hsla = p.info.opacity(p.mention_tint()).into();
    let make_run = |len: usize, st: Option<&crate::markdown::InlineStyle>, mention: bool| -> TextRun {
        let bold = st.is_some_and(|s| s.bold);
        let italic = st.is_some_and(|s| s.italic) || base_italic;
        let is_code = st.is_some_and(|s| s.code);
        let is_link = st.is_some_and(|s| s.link);
        let strike = st.is_some_and(|s| s.strike);
        let is_mention = mention && !is_code && !is_link;
        let mut f: Font = if is_code { font("Consolas") } else { font(reply_font()) };
        f.weight = if is_mention || bold {
            FontWeight::SEMIBOLD
        } else if is_code {
            FontWeight::NORMAL
        } else {
            weight
        };
        f.style = if italic { FontStyle::Italic } else { FontStyle::Normal };
        let run_color: Hsla = if is_mention {
            mention_fg
        } else if is_code || is_link || bold {
            p.ink.into()
        } else {
            color
        };
        TextRun {
            len,
            font: f,
            color: run_color,
            // Inline code: `rounded bg-paper-sunken` highlight (runs cannot carry padding or size,
            // so the sunken background is the parity cue available in a rich-text run).
            background_color: if is_mention {
                Some(mention_bg)
            } else if is_code {
                Some(p.paper_sunken.into())
            } else {
                None
            },
            underline: if is_link {
                Some(UnderlineStyle { thickness: px(1.), color: Some(p.ink.into()), wavy: false })
            } else {
                None
            },
            strikethrough: if strike {
                Some(StrikethroughStyle { thickness: px(1.), color: Some(color) })
            } else {
                None
            },
        }
    };
    let mentions = mention_ranges(text);
    let emit = |runs: &mut Vec<TextRun>, start: usize, end: usize, st: Option<&crate::markdown::InlineStyle>| {
        let mut cur = start;
        let in_mention = !st.is_some_and(|s| s.code || s.link);
        if in_mention && !mentions.is_empty() {
            for (ms, me) in &mentions {
                let a = (*ms).max(start);
                let b = (*me).min(end);
                if b <= a {
                    continue;
                }
                if a > cur {
                    runs.push(make_run(a - cur, st, false));
                }
                runs.push(make_run(b - a, st, true));
                cur = b;
                if cur >= end {
                    break;
                }
            }
        }
        if cur < end {
            runs.push(make_run(end - cur, st, false));
        }
    };
    for (range, st) in &inline.spans {
        // Defensive clamping: spans come from the parser in byte ranges, but a stale or
        // odd range must never make `with_runs` panic.
        let start = range.start.min(total);
        let end = range.end.min(total);
        if end <= start || end <= pos {
            continue;
        }
        let start = start.max(pos);
        if start > pos {
            emit(&mut runs, pos, start, None);
        }
        emit(&mut runs, start, end, Some(st));
        pos = end;
    }
    if pos < total {
        emit(&mut runs, pos, total, None);
    }
    runs
}

fn inline_element(
    sel_id: &str,
    inline: &Inline,
    p: &Palette,
    color: Rgba,
    size: f32,
    line_height: f32,
    weight: Option<FontWeight>,
    base_italic: bool,
) -> AnyElement {
    let color_hsla: Hsla = color.into();
    let base_weight = weight.unwrap_or(FontWeight::NORMAL);
    let mut el = div()
        .w_full()
        .min_w(px(0.))
        .text_size(px(size))
        .line_height(px(line_height))
        .text_color(color)
        .whitespace_normal()
        .when_some(weight, |d, w| d.font_weight(w));
    if inline.text.is_empty() {
        el = el.child(" ");
    } else {
        let runs = inline_runs(inline, p, color_hsla, base_weight, base_italic);
        el = el.child(
            SelectableRichText::new(
                ElementId::Name(format!("chat_sel_{sel_id}").into()),
                inline.text.clone(),
            )
            .with_runs(runs),
        );
    }
    el.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn code_colours_cover_every_byte() {
        let p = Palette::light();
        for code in ["fn main() {\n    let s = \"héllo — ok\"; // note\n}\n", "\n\n", "x", "<div class=\"a\">ü</div>\r\nnext"] {
            let runs = code_runs(code, "rust", &p).or_else(|| code_runs(code, "html", &p)).expect("runs");
            assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), code.len(), "{code:?}");
        }
        assert!(code_runs("plain", "", &p).is_none());
        assert!(code_runs("don't https://x", "text", &p).is_none());
        assert!(code_runs(&"x".repeat(20_001), "rust", &p).is_none());
    }

    #[test]
    fn code_colours_are_readable_in_light_and_dark() {
        let code = "fn f() { let s = \"a\"; 42 } // c\n<div class=\"x\">";
        for p in [Palette::light(), Palette::dark()] {
            for run in code_runs(code, "rust", &p).unwrap().into_iter().chain(code_runs(code, "html", &p).unwrap()) {
                let c: Rgba = run.color.into();
                let ratio = crate::appearance::contrast(p.paper_sunken, c);
                assert!(ratio >= 4.49, "{c:?} on paper_sunken is {ratio:.2}");
            }
        }
    }
}
