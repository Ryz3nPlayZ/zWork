//! Markdown -> simple block model for GPUI rendering (pulldown-cmark).
//!
//! Covers what chat replies use in practice: headings, paragraphs with
//! bold/italic/strikethrough/inline code/links, fenced code blocks, (nested /
//! task) lists, block quotes, rules, standalone images and GFM tables.
//! ```ui and ```chart blocks that parse become `Ui` / `Chart`; math and mermaid stay as code.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::ui_blocks::{parse_chart_spec, parse_ui, ChartSpec, UiPart};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
}

impl InlineStyle {
    fn is_plain(&self) -> bool {
        !self.bold && !self.italic && !self.strike && !self.code && !self.link
    }
}

#[derive(Clone, Debug, Default)]
pub struct Inline {
    pub text: String,
    pub spans: Vec<(Range<usize>, InlineStyle)>,
}

impl Inline {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// One list entry: its inline text, optional GFM task checkbox state, and nested blocks
/// (nested lists, code blocks, quotes, rules).
#[derive(Clone, Debug, Default)]
pub struct ListItem {
    pub inline: Inline,
    pub checked: Option<bool>,
    pub children: Vec<MdBlock>,
}

#[derive(Clone, Debug)]
pub enum MdBlock {
    Heading(u8, Inline),
    Paragraph(Inline),
    Code { lang: String, code: String },
    List { ordered: bool, start: Option<u64>, items: Vec<ListItem> },
    Quote(Inline),
    Image { alt: String, url: String },
    Rule,
    Table { headers: Vec<Vec<Inline>>, rows: Vec<Vec<Vec<Inline>>> },
    /// A ```ui block with at least one valid line.
    Ui(Vec<UiPart>),
    /// A ```chart block whose JSON can be drawn.
    Chart(ChartSpec),
}

/// Lists nested deeper than this are drawn flat at the last level. Parsing,
/// drawing and dropping a list all go one call deeper per level, and a reply
/// can nest thousands: that used to end the app, again on every start.
const MAX_LIST_DEPTH: usize = 8;

/// Where a code fence that hasn't closed yet starts (byte offset), and its language:
/// the reply is still streaming it (Message.tsx `openFenceStart`). Fences follow CommonMark,
/// as the markdown parser does, so splitting the text here agrees with how it is drawn.
pub fn open_fence(md: &str) -> Option<(usize, String)> {
    use crate::artifacts::{is_fence_close, parse_fence_open};
    let mut open: Option<(usize, char, usize, String)> = None;
    let mut at = 0;
    for line in md.split('\n') {
        let l = line.trim_end_matches('\r');
        match &open {
            None => open = parse_fence_open(l).map(|(ch, len, info)| (at, ch, len, info)),
            Some((_, ch, len, _)) if is_fence_close(l, *ch, *len) => open = None,
            Some(_) => {}
        }
        at += line.len() + 1;
    }
    open.map(|(at, _, _, info)| (at, info.split_whitespace().next().unwrap_or("").to_string()))
}

pub fn parse_markdown(src: &str) -> Vec<MdBlock> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    let mut it = Parser::new_ext(src, options).peekable();
    parse_blocks(&mut it)
}

fn parse_blocks<'a, I>(it: &mut std::iter::Peekable<I>) -> Vec<MdBlock>
where
    I: Iterator<Item = Event<'a>>,
{
    let mut out = Vec::new();
    while let Some(ev) = it.next() {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                let inline = collect_inline(it);
                out.push(MdBlock::Heading(level as u8, inline));
            }
            Event::Start(Tag::Paragraph) => {
                // A paragraph that opens with an image (`![alt](url)`) becomes an Image block.
                // Anything after the image in the same paragraph is kept as trailing text.
                if matches!(it.peek(), Some(Event::Start(Tag::Image { .. }))) {
                    if let Some(Event::Start(Tag::Image { dest_url, .. })) = it.next() {
                        let mut alt = String::new();
                        for ev in it.by_ref() {
                            match ev {
                                Event::End(TagEnd::Image) => break,
                                Event::Text(t) => alt.push_str(&t),
                                Event::Code(t) => alt.push_str(&t),
                                _ => {}
                            }
                        }
                        let mut trailing = Inline::default();
                        let mut style = InlineStyle::default();
                        loop {
                            match it.next() {
                                Some(Event::End(TagEnd::Paragraph)) | None => break,
                                Some(ev) => {
                                    apply_inline_event(&mut trailing, &mut style, ev);
                                }
                            }
                        }
                        out.push(MdBlock::Image { alt: alt.trim().to_string(), url: dest_url.to_string() });
                        if !trailing.is_empty() {
                            out.push(MdBlock::Paragraph(trailing));
                        }
                        continue;
                    }
                }
                let inline = collect_inline(it);
                if !inline.is_empty() {
                    out.push(MdBlock::Paragraph(inline));
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                out.push(parse_code_block(it, kind));
            }
            Event::Start(Tag::List(start)) => {
                out.push(parse_list(it, start, 1));
            }
            Event::Start(Tag::BlockQuote(_)) => {
                let inline = collect_inline(it);
                out.push(MdBlock::Quote(inline));
            }
            Event::Start(Tag::Table(_)) => {
                out.push(parse_table(it));
            }
            Event::Rule => out.push(MdBlock::Rule),
            _ => {}
        }
    }
    out
}

/// Consumes events until `TagEnd::List`, collecting items (which may contain nested lists).
fn parse_list<'a, I>(it: &mut std::iter::Peekable<I>, start: Option<u64>, depth: usize) -> MdBlock
where
    I: Iterator<Item = Event<'a>>,
{
    let ordered = start.is_some();
    let mut items = Vec::new();
    while let Some(next) = it.next() {
        match next {
            Event::End(TagEnd::List(_)) => break,
            Event::Start(Tag::Item) => items.push(parse_item(it, depth)),
            _ => {}
        }
    }
    MdBlock::List { ordered, start, items }
}

/// Parses one list item: leading inline text (tight or loose paragraph), task marker,
/// and nested blocks (nested lists, code blocks, quotes, tables, rules).
fn parse_item<'a, I>(it: &mut std::iter::Peekable<I>, depth: usize) -> ListItem
where
    I: Iterator<Item = Event<'a>>,
{
    let mut item = ListItem::default();
    let mut style = InlineStyle::default();
    // Items of lists past the depth limit, read as lines of this one.
    let mut flat = 0usize;
    loop {
        let Some(ev) = it.next() else { break };
        match ev {
            Event::End(TagEnd::Item) if flat > 0 => flat -= 1,
            Event::End(TagEnd::Item) => break,
            Event::Start(Tag::List(_)) if depth >= MAX_LIST_DEPTH => {}
            Event::Start(Tag::Paragraph | Tag::Item) => {
                flat += usize::from(matches!(ev, Event::Start(Tag::Item)));
                if !item.inline.text.is_empty() && !item.inline.text.ends_with('\n') {
                    item.inline.text.push('\n');
                }
            }
            Event::End(TagEnd::Paragraph) => {}
            Event::TaskListMarker(checked) => item.checked = Some(checked),
            Event::Start(Tag::List(start)) => item.children.push(parse_list(it, start, depth + 1)),
            Event::Start(Tag::CodeBlock(kind)) => item.children.push(parse_code_block(it, kind)),
            Event::Start(Tag::BlockQuote(_)) => item.children.push(MdBlock::Quote(collect_inline(it))),
            Event::Start(Tag::Table(_)) => item.children.push(parse_table(it)),
            Event::Rule => item.children.push(MdBlock::Rule),
            Event::Start(Tag::Image { .. }) => {
                // Inline image inside a list item: keep its alt text only.
                let mut alt = String::new();
                for e in it.by_ref() {
                    match e {
                        Event::End(TagEnd::Image) => break,
                        Event::Text(t) => alt.push_str(&t),
                        _ => {}
                    }
                }
                push_styled(&mut item.inline, &style, &alt);
            }
            other => {
                apply_inline_event(&mut item.inline, &mut style, other);
            }
        }
    }
    item
}

fn parse_code_block<'a, I>(it: &mut std::iter::Peekable<I>, kind: CodeBlockKind<'_>) -> MdBlock
where
    I: Iterator<Item = Event<'a>>,
{
    let lang = match kind {
        CodeBlockKind::Fenced(l) => l.lines().next().unwrap_or("").trim().to_string(),
        CodeBlockKind::Indented => String::new(),
    };
    let mut code = String::new();
    for ev in it.by_ref() {
        match ev {
            Event::Text(t) => code.push_str(&t),
            Event::End(TagEnd::CodeBlock) => break,
            _ => {}
        }
    }
    let code = code.trim_end_matches('\n').to_string();
    // Blocks that don't parse stay as code, so nothing in the reply is lost.
    match lang.as_str() {
        "ui" => {
            let parts = parse_ui(&code);
            if !parts.is_empty() {
                return MdBlock::Ui(parts);
            }
        }
        "chart" => {
            if let Some(spec) = parse_chart_spec(&code) {
                return MdBlock::Chart(spec);
            }
        }
        _ => {}
    }
    MdBlock::Code { lang, code }
}

fn parse_table<'a, I>(it: &mut std::iter::Peekable<I>) -> MdBlock
where
    I: Iterator<Item = Event<'a>>,
{
    let mut headers: Vec<Vec<Inline>> = Vec::new();
    let mut rows: Vec<Vec<Vec<Inline>>> = Vec::new();
    let mut in_head = false;
    while let Some(next) = it.next() {
        match next {
            Event::End(TagEnd::Table) => break,
            Event::Start(Tag::TableHead) => in_head = true,
            Event::End(TagEnd::TableHead) => in_head = false,
            Event::Start(Tag::TableRow) => rows.push(Vec::new()),
            Event::Start(Tag::TableCell) => {
                let cell = collect_inline(it);
                if in_head {
                    headers.push(vec![cell]);
                } else if let Some(row) = rows.last_mut() {
                    row.push(vec![cell]);
                }
            }
            _ => {}
        }
    }
    rows.retain(|r| !r.is_empty());
    MdBlock::Table { headers, rows }
}

fn collect_inline<'a, I>(it: &mut std::iter::Peekable<I>) -> Inline
where
    I: Iterator<Item = Event<'a>>,
{
    let mut out = Inline::default();
    let mut style = InlineStyle::default();
    while let Some(ev) = it.next() {
        if !apply_inline_event(&mut out, &mut style, ev) {
            break;
        }
    }
    out
}

/// Applies one inline-level event to `out`; returns `false` when it closes the enclosing
/// inline container (paragraph / heading / item / quote / table cell).
fn apply_inline_event(out: &mut Inline, style: &mut InlineStyle, ev: Event<'_>) -> bool {
    match ev {
        Event::End(tag) => match tag {
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::Item
            | TagEnd::BlockQuote(_)
            | TagEnd::TableCell
            | TagEnd::TableHead
            | TagEnd::TableRow => return false,
            TagEnd::Strong => style.bold = false,
            TagEnd::Emphasis => style.italic = false,
            TagEnd::Strikethrough => style.strike = false,
            TagEnd::Link => style.link = false,
            _ => {}
        },
        Event::Start(tag) => match tag {
            Tag::Strong => style.bold = true,
            Tag::Emphasis => style.italic = true,
            Tag::Strikethrough => style.strike = true,
            Tag::Link { .. } => style.link = true,
            _ => {}
        },
        Event::Text(t) => push_styled(out, style, &t),
        Event::Code(t) => {
            let mut code = *style;
            code.code = true;
            push_styled(out, &code, &t);
        }
        Event::SoftBreak => out.text.push(' '),
        Event::HardBreak => out.text.push('\n'),
        Event::Html(t) | Event::InlineHtml(t) => push_styled(out, style, &t),
        Event::TaskListMarker(checked) => out.text.push_str(if checked { "[x] " } else { "[ ] " }),
        _ => {}
    }
    true
}

fn push_styled(out: &mut Inline, style: &InlineStyle, text: &str) {
    if text.is_empty() {
        return;
    }
    let start = out.text.len();
    out.text.push_str(text);
    let end = out.text.len();
    if !style.is_plain() {
        out.spans.push((start..end, *style));
    }
}

/// Strips markdown syntax for previews/plain titles.
pub fn strip_markdown(src: &str) -> String {
    let mut text = String::new();
    strip_blocks(&parse_markdown(src), &mut text);
    text.trim().to_string()
}

fn strip_blocks(blocks: &[MdBlock], text: &mut String) {
    for block in blocks {
        match block {
            MdBlock::Heading(_, i) | MdBlock::Paragraph(i) | MdBlock::Quote(i) => text.push_str(&i.text),
            MdBlock::Code { code, .. } => text.push_str(code),
            MdBlock::Image { alt, .. } => text.push_str(alt),
            MdBlock::List { items, .. } => {
                for item in items {
                    text.push_str(&item.inline.text);
                    text.push('\n');
                    strip_blocks(&item.children, text);
                }
            }
            MdBlock::Rule | MdBlock::Chart(_) | MdBlock::Ui(_) => {}
            MdBlock::Table { headers, rows } => {
                for r in headers.iter().chain(rows.iter().flatten()) {
                    for c in r {
                        text.push_str(&c.text);
                        text.push(' ');
                    }
                }
            }
        }
        text.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_paragraphs_and_code() {
        let blocks = parse_markdown("# Title\n\nHello **bold** and `code`.\n\n```rust\nfn main() {}\n```\n");
        assert!(matches!(blocks[0], MdBlock::Heading(1, _)));
        match &blocks[1] {
            MdBlock::Paragraph(i) => {
                assert!(i.text.contains("Hello bold and code."));
                assert!(i.spans.iter().any(|(_, s)| s.bold));
                assert!(i.spans.iter().any(|(_, s)| s.code));
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
        assert!(matches!(&blocks[2], MdBlock::Code { lang, code } if lang == "rust" && code.contains("fn main")));
    }

    #[test]
    fn parses_lists_and_tables() {
        let blocks = parse_markdown("- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert!(matches!(&blocks[0], MdBlock::List { ordered: false, items, .. } if items.len() == 2));
        assert!(matches!(&blocks[1], MdBlock::Table { headers, rows } if headers.len() == 2 && rows.len() == 1));
    }

    #[test]
    fn parses_nested_task_lists_and_images() {
        let src = "- parent\n  - child **bold**\n- [x] done\n- [ ] todo\n\n![Chart](https://example.com/a.png)\n";
        let blocks = parse_markdown(src);
        match &blocks[0] {
            MdBlock::List { ordered: false, items, .. } => {
                assert_eq!(items.len(), 3);
                assert_eq!(items[0].inline.text.trim(), "parent");
                assert_eq!(items[0].children.len(), 1);
                match &items[0].children[0] {
                    MdBlock::List { items: kids, .. } => {
                        assert_eq!(kids.len(), 1);
                        assert_eq!(kids[0].inline.text.trim(), "child bold");
                        assert!(kids[0].inline.spans.iter().any(|(_, s)| s.bold));
                    }
                    other => panic!("expected nested list, got {other:?}"),
                }
                assert_eq!(items[1].checked, Some(true));
                assert_eq!(items[1].inline.text, "done");
                assert_eq!(items[2].checked, Some(false));
            }
            other => panic!("expected list, got {other:?}"),
        }
        assert!(matches!(&blocks[1], MdBlock::Image { alt, url } if alt == "Chart" && url == "https://example.com/a.png"));
    }

    #[test]
    fn ui_and_chart_fences_become_blocks_and_bad_ones_stay_code() {
        let src = "```ui\n{\"type\":\"choice\",\"text\":\"Yes\"}\n```\n\n```chart\n{\"type\":\"bar\",\"x\":\"a\",\"series\":[\"v\"],\"data\":[{\"a\":\"x\",\"v\":1}]}\n```\n\n```ui\nnot json\n```\n\n```chart\n{oops\n```\n";
        let blocks = parse_markdown(src);
        assert!(matches!(&blocks[0], MdBlock::Ui(parts) if parts.len() == 1));
        assert!(matches!(&blocks[1], MdBlock::Chart(_)));
        assert!(matches!(&blocks[2], MdBlock::Code { lang, code } if lang == "ui" && code == "not json"));
        assert!(matches!(&blocks[3], MdBlock::Code { lang, .. } if lang == "chart"));
    }

    #[test]
    fn finds_the_fence_still_streaming() {
        assert_eq!(open_fence("Hi\n```ui\ncard: A"), Some((3, "ui".into())));
        assert_eq!(open_fence("```chart\n{}\n```\nDone"), None);
        assert_eq!(open_fence("    ```ui\nindented code, not a fence"), None);
        assert_eq!(open_fence("~~~\n```ui\ncard\n~~~\nmore"), None);
        assert_eq!(open_fence("Hi\r\n```chart\r\n{"), Some((4, "chart".into())));
        assert_eq!(open_fence("````ui\n```\nstill open"), Some((0, "ui".into())));
    }

    fn depth(blocks: &[MdBlock]) -> usize {
        blocks.iter().map(|b| match b {
            MdBlock::List { items, .. } => 1 + items.iter().map(|i| depth(&i.children)).max().unwrap_or(0),
            _ => 0,
        }).max().unwrap_or(0)
    }

    /// On a thread with the 1 MB stack a Windows main thread has: running out ends the whole test run.
    #[test]
    fn deep_nesting_never_runs_out_of_stack() {
        std::thread::Builder::new().stack_size(1 << 20).spawn(|| {
            let n = 20_000;
            let mut hostile: Vec<String> = ["- ", "1. ", "> ", "- > ", "[", "![", "**", "*a ", "~~", "<div>", "`", "|", "- [ ] "].iter().map(|s| s.repeat(n)).collect();
            hostile.push((0..400).map(|i| format!("{}- line {i}\n", "  ".repeat(i))).collect());
            hostile.push(format!("| a |\n|---|\n| {} |", "[".repeat(n)));
            hostile.push(format!("$${}$$", "{".repeat(n)));
            for open in ["[", "{\"a\":", "{\"type\":\"card\",\"items\":["] {
                for lang in ["ui", "chart", "html", "svg", "mermaid", "json"] {
                    hostile.push(format!("```{lang}\n{}\n```", open.repeat(n)));
                }
            }
            for src in hostile {
                let src = format!("{src}x");
                let blocks = parse_markdown(&src);
                assert!(depth(&blocks) <= MAX_LIST_DEPTH);
                strip_markdown(&src);
                crate::artifacts::split_message(&src);
                crate::artifacts::split_streaming(&src);
                crate::files::reply_file_paths(&src);
            }
        }).unwrap().join().unwrap();
    }

    #[test]
    fn lists_past_the_limit_keep_their_text() {
        let src: String = (0..12).map(|i| format!("{}- line {i}\n", "  ".repeat(i))).collect();
        let text = strip_markdown(&src);
        for i in 0..12 {
            assert!(text.contains(&format!("line {i}")), "{text}");
        }
        let blocks = parse_markdown("- a\n  - b\n- c\n");
        assert!(matches!(&blocks[0], MdBlock::List { items, .. } if items.len() == 2 && items[1].inline.text == "c"));
    }

    #[test]
    fn ordered_list_keeps_start() {
        let blocks = parse_markdown("3. three\n4. four\n");
        assert!(matches!(&blocks[0], MdBlock::List { ordered: true, start: Some(3), items, .. } if items.len() == 2));
    }
}
