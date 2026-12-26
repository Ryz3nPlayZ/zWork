//! Turns assistant output into real artifacts: explicit sidebar documents
//! (`[[DOCUMENT kind=doc title="…"]] … [[/DOCUMENT]]`, plus legacy
//! `[[ARTIFACT …]]`), and substantial fenced blocks (pages, diagrams, charts,
//! spreadsheets and long code) become first-class cards that open in the
//! artifact side panel. Everything else stays ordinary markdown.

use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtifactKind {
    Document,
    Spreadsheet,
    Chart,
    Code,
    Web,
    Svg,
    Mermaid,
    React,
}

impl ArtifactKind {
    /// Short kind name used on cards, in the panel toolbar and in menus.
    pub fn label(self) -> &'static str {
        match self {
            ArtifactKind::Document => "Document",
            ArtifactKind::Spreadsheet => "Spreadsheet",
            ArtifactKind::Chart => "Chart",
            ArtifactKind::Code => "Code",
            ArtifactKind::Web => "Web page",
            ArtifactKind::Svg => "SVG",
            ArtifactKind::Mermaid => "Diagram",
            ArtifactKind::React => "React",
        }
    }

    /// Whether a rendered preview exists (otherwise the artifact is code-only).
    pub fn has_preview(self) -> bool {
        !matches!(self, ArtifactKind::Code | ArtifactKind::React)
    }

    /// The tab the panel opens on.
    pub fn default_tab(self) -> ArtifactTab {
        if self.has_preview() {
            ArtifactTab::Preview
        } else {
            ArtifactTab::Code
        }
    }

    /// Whether the artifact can be opened directly in the system browser.
    pub fn opens_in_browser(self) -> bool {
        matches!(self, ArtifactKind::Web | ArtifactKind::Svg)
    }

    /// Label for the preview tab, which changes per kind.
    pub fn preview_tab_label(self) -> &'static str {
        match self {
            ArtifactKind::Spreadsheet => "Table",
            ArtifactKind::Chart => "Chart",
            ArtifactKind::Mermaid => "Diagram",
            _ => "Preview",
        }
    }

    /// Label for the source tab.
    pub fn source_tab_label(self) -> &'static str {
        match self {
            ArtifactKind::Document | ArtifactKind::Spreadsheet | ArtifactKind::Chart | ArtifactKind::Mermaid => "Source",
            _ => "Code",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactTab {
    Preview,
    Code,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Artifact {
    pub title: String,
    pub kind: ArtifactKind,
    pub language: String,
    pub content: String,
    pub filename: String,
}

impl Artifact {
    pub fn line_count(&self) -> usize {
        self.content.lines().count().max(1)
    }

    /// "Document · 64 lines", "Python · 48 lines", "Web page · 31 lines".
    pub fn subtitle(&self) -> String {
        let n = self.line_count();
        let lines = if n == 1 { "1 line".to_string() } else { format!("{n} lines") };
        let what = match self.kind {
            ArtifactKind::Code => {
                let label = language_label(&self.language);
                if label.is_empty() {
                    "Code".to_string()
                } else {
                    label
                }
            }
            other => other.label().to_string(),
        };
        format!("{what} · {lines}")
    }
}

/// A message is a short sequence of ordinary markdown and artifact cards.
#[derive(Clone, Debug, PartialEq)]
pub enum MessageSegment {
    Markdown(String),
    Artifact { artifact: Artifact, /// position among the artifacts in this message
        index: usize },
}

/// An explicit `[[DOCUMENT …]]` block whose closing tag has not arrived yet
/// (still streaming). The UI shows a quiet "creating" card instead of the raw
/// machine syntax.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingArtifact {
    pub title: String,
    pub kind: ArtifactKind,
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

thread_local! {
    static SEGMENT_CACHE: RefCell<HashMap<String, Vec<MessageSegment>>> = RefCell::new(HashMap::new());
}

/// Parses a settled message, caching the result (the whole thread re-renders
/// on every streamed token).
pub fn split_message(src: &str) -> Vec<MessageSegment> {
    SEGMENT_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(hit) = map.get(src) {
            return hit.clone();
        }
        let segments = parse_message(src).0;
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(src.to_string(), segments.clone());
        segments
    })
}

/// Parses streaming text: complete artifacts are already extracted, and an
/// unfinished explicit block is returned separately so it can be shown as a
/// "creating" card.
pub fn split_streaming(src: &str) -> (Vec<MessageSegment>, Option<PendingArtifact>) {
    parse_message(src)
}

/// Streaming helper: hide a trailing, unfinished explicit artifact block from
/// plain streaming text (the fast path when the reply has no artifacts at all).
pub fn strip_pending_block(src: &str) -> (&str, Option<PendingArtifact>) {
    pending_prefix(src)
}

fn pending_prefix(src: &str) -> (&str, Option<PendingArtifact>) {
    let mut cursor = 0usize;
    let mut in_fence: Option<(char, usize)> = None;
    while cursor < src.len() {
        let line_end = src[cursor..].find('\n').map(|p| cursor + p + 1).unwrap_or(src.len());
        let line = &src[cursor..line_end];
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if let Some((ch, len)) = in_fence {
            if indent <= 3 && is_fence_close(line, ch, len) {
                in_fence = None;
            }
            cursor = line_end;
            continue;
        }
        if indent <= 3 {
            if let Some((ch, len, _)) = parse_fence_open(line) {
                in_fence = Some((ch, len));
                cursor = line_end;
                continue;
            }
        }
        if let Some((marker_at, header)) = find_explicit_header(line) {
            let body_start = cursor + header.body_start;
            if find_closing(src, body_start, &header.keyword).is_none() {
                let pending = PendingArtifact {
                    title: pending_title(&header),
                    kind: pending_kind(&header),
                };
                return (&src[..cursor + marker_at], Some(pending));
            }
            cursor = line_end;
            continue;
        }
        if indent <= 3 {
            if let Some(partial_at) = find_partial_header(line) {
                return (
                    &src[..cursor + partial_at],
                    Some(PendingArtifact { title: "Artifact".into(), kind: ArtifactKind::Document }),
                );
            }
        }
        cursor = line_end;
    }
    (src, None)
}

fn parse_message(src: &str) -> (Vec<MessageSegment>, Option<PendingArtifact>) {
    let mut segments: Vec<MessageSegment> = Vec::new();
    let mut prose = String::new();
    let mut artifact_index = 0usize;
    let mut pending: Option<PendingArtifact> = None;
    let mut cursor = 0usize;

    while cursor < src.len() {
        let line_end = src[cursor..].find('\n').map(|p| cursor + p + 1).unwrap_or(src.len());
        let line = &src[cursor..line_end];
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();

        // Explicit sidebar-document block, outside code fences. The opening
        // marker may start the line or follow prose directly on the same line
        // (`…filter.[[DOCUMENT …]]`) — e.g. when a reply's text and the block
        // emitted by the artifact tool end up glued together while streaming.
        if let Some((marker_at, header)) = find_explicit_header(line) {
            let body_start = cursor + header.body_start;
            let before = &line[..marker_at];
            if let Some((body_end, close_end)) = find_closing(src, body_start, &header.keyword) {
                if !before.trim().is_empty() {
                    prose.push_str(before);
                }
                let body = src[body_start..body_end].trim();
                if !body.is_empty() {
                    flush_prose(&mut prose, &mut segments);
                    let artifact = artifact_from_explicit(&header, body);
                    segments.push(MessageSegment::Artifact { artifact, index: artifact_index });
                    artifact_index += 1;
                }
                cursor = close_end;
                if src[cursor..].starts_with('\n') {
                    cursor += 1;
                }
                continue;
            }
            // The closing tag hasn't streamed in yet.
            if !before.trim().is_empty() {
                prose.push_str(before);
            }
            flush_prose(&mut prose, &mut segments);
            pending = Some(PendingArtifact {
                title: pending_title(&header),
                kind: pending_kind(&header),
            });
            break;
        }
        if indent <= 3 {
            if let Some(partial_at) = find_partial_header(line) {
                let before = &line[..partial_at];
                if !before.trim().is_empty() {
                    prose.push_str(before);
                }
                flush_prose(&mut prose, &mut segments);
                pending = Some(PendingArtifact { title: "Artifact".into(), kind: ArtifactKind::Document });
                break;
            }
        }

        // Fenced code block.
        if indent <= 3 {
            if let Some((ch, len, info)) = parse_fence_open(line) {
                if let Some((close_start, close_end)) = find_fence_close(src, line_end, ch, len) {
                    let body = src[line_end..close_start].trim_end_matches('\n');
                    let lang = fence_language(&info);
                    if let Some(artifact) = artifact_from_fence(&lang, body, None) {
                        flush_prose(&mut prose, &mut segments);
                        segments.push(MessageSegment::Artifact { artifact, index: artifact_index });
                        artifact_index += 1;
                    } else {
                        prose.push_str(&src[cursor..close_end]);
                    }
                    cursor = close_end;
                    if src[cursor..].starts_with('\n') {
                        cursor += 1;
                    }
                    continue;
                }
                // Unclosed fence while streaming: keep it as text.
                prose.push_str(&src[cursor..]);
                break;
            }
        }

        prose.push_str(line);
        cursor = line_end;
    }

    flush_prose(&mut prose, &mut segments);
    (segments, pending)
}

fn flush_prose(prose: &mut String, out: &mut Vec<MessageSegment>) {
    let text = prose.trim();
    if !text.is_empty() {
        out.push(MessageSegment::Markdown(text.to_string()));
    }
    prose.clear();
}

fn is_fence_char(b: u8) -> bool {
    b == b'`' || b == b'~'
}

/// `(fence_char, fence_len, info_string)` for an opening fence line.
pub(crate) fn parse_fence_open(line: &str) -> Option<(char, usize, String)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && i < 4 && bytes[i] == b' ' {
        i += 1;
    }
    if i > 3 || i >= bytes.len() || !is_fence_char(bytes[i]) {
        return None;
    }
    let ch = bytes[i] as char;
    let start = i;
    while i < bytes.len() && bytes[i] as char == ch {
        i += 1;
    }
    let len = i - start;
    if len < 3 {
        return None;
    }
    let rest = line[i..].trim();
    // Backtick info strings cannot contain a backtick (CommonMark).
    if ch == '`' && rest.contains('`') {
        return None;
    }
    Some((ch, len, rest.to_string()))
}

pub(crate) fn is_fence_close(line: &str, ch: char, len: usize) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && i < 4 && bytes[i] == b' ' {
        i += 1;
    }
    if i > 3 {
        return false;
    }
    let start = i;
    while i < bytes.len() && bytes[i] as char == ch {
        i += 1;
    }
    let run = i - start;
    run >= len && line[i..].trim().is_empty()
}

/// Finds the closing fence line: returns `(start_of_close_line, end_after_close_line)`.
fn find_fence_close(src: &str, mut cursor: usize, ch: char, len: usize) -> Option<(usize, usize)> {
    while cursor < src.len() {
        let line_end = src[cursor..].find('\n').map(|p| cursor + p + 1).unwrap_or(src.len());
        let line = &src[cursor..line_end];
        if is_fence_close(line, ch, len) {
            let close_end = cursor + line.trim_end_matches('\n').trim_end_matches('\r').len();
            return Some((cursor, close_end));
        }
        cursor = line_end;
    }
    None
}

fn fence_language(info: &str) -> String {
    let first = info.split_whitespace().next().unwrap_or("");
    normalize_lang(first.trim_matches(|c| c == '{' || c == '}' || c == '.'))
}

pub fn normalize_lang(raw: &str) -> String {
    let l = raw.trim().trim_matches(|c| c == '{' || c == '}' || c == '.').to_ascii_lowercase();
    match l.as_str() {
        "js" | "mjs" | "cjs" | "node" => "javascript".into(),
        "ts" | "mts" => "typescript".into(),
        "py" | "python3" => "python".into(),
        "rs" => "rust".into(),
        "sh" | "shell" | "zsh" => "bash".into(),
        "yml" => "yaml".into(),
        "htm" | "html5" => "html".into(),
        "md" | "markdown" => "markdown".into(),
        "ps1" | "pwsh" => "powershell".into(),
        "cs" | "c#" => "csharp".into(),
        "c++" | "cc" | "cxx" => "cpp".into(),
        "rb" => "ruby".into(),
        "kt" => "kotlin".into(),
        "golang" => "go".into(),
        "jsonc" | "json5" => "json".into(),
        "svg+xml" => "svg".into(),
        "tsv" | "tab" => "tsv".into(),
        _ => l,
    }
}

pub fn language_label(lang: &str) -> String {
    match normalize_lang(lang).as_str() {
        "" | "text" | "txt" | "plaintext" => "Code".into(),
        "javascript" => "JavaScript".into(),
        "typescript" => "TypeScript".into(),
        "jsx" => "React JSX".into(),
        "tsx" => "React TSX".into(),
        "python" => "Python".into(),
        "rust" => "Rust".into(),
        "go" => "Go".into(),
        "csharp" => "C#".into(),
        "cpp" => "C++".into(),
        "bash" => "Bash".into(),
        "powershell" => "PowerShell".into(),
        "html" => "HTML".into(),
        "css" => "CSS".into(),
        "json" => "JSON".into(),
        "yaml" => "YAML".into(),
        "xml" => "XML".into(),
        "sql" => "SQL".into(),
        "markdown" => "Markdown".into(),
        "tsv" => "TSV".into(),
        "csv" => "CSV".into(),
        "mermaid" => "Mermaid".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}

struct ExplicitHeader {
    /// "document" or "artifact" (the closing tag must match).
    keyword: String,
    attrs: HashMap<String, String>,
    /// First byte after the opening `]]`.
    body_start: usize,
}

fn parse_explicit_header(line: &str) -> Option<ExplicitHeader> {
    // Up to three leading spaces are allowed before the block marker.
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (keyword, prefix_len) = if lower.starts_with("[[document") {
        ("document", "[[document".len())
    } else if lower.starts_with("[[artifact") {
        ("artifact", "[[artifact".len())
    } else {
        return None;
    };
    // Must be followed by whitespace or the end of the opening tag, so
    // `[[DOCUMENTATION]]` isn't treated as a block.
    let after = trimmed.as_bytes().get(prefix_len).copied();
    if !matches!(after, Some(b' ') | Some(b'\t') | Some(b']')) {
        return None;
    }
    let open_end_rel = trimmed[prefix_len..].find("]]")?;
    let open_end = prefix_len + open_end_rel;
    let attrs_src = &trimmed[prefix_len..open_end];
    Some(ExplicitHeader {
        keyword: keyword.to_string(),
        attrs: parse_attrs(attrs_src),
        // Byte offset just past `]]`, relative to the start of `line`.
        body_start: indent + open_end + 2,
    })
}

/// Finds an explicit `[[DOCUMENT …]]` / `[[ARTIFACT …]]` header anywhere on a
/// line. The marker may start the line or follow prose directly on the same
/// line (`…filter.[[DOCUMENT …]]`). Markers inside inline code spans are
/// ignored. Returns `(byte_offset_of_marker_in_line, header)`, with
/// `header.body_start` already relative to the start of `line`.
fn find_explicit_header(line: &str) -> Option<(usize, ExplicitHeader)> {
    let leading = line.len() - line.trim_start_matches(' ').len();
    let mut search = 0usize;
    while let Some(rel) = line[search..].find("[[") {
        let start = search + rel;
        let at_line_start = line[..start].trim().is_empty();
        // A marker that begins the line keeps the 4-space indented-code rule;
        // mid-line markers can follow prose directly.
        if !(at_line_start && leading > 3) {
            // Odd number of backticks before it → inside an inline code span.
            let ticks = line[..start].bytes().filter(|b| *b == b'`').count();
            if ticks % 2 == 0 {
                if let Some(mut header) = parse_explicit_header(&line[start..]) {
                    header.body_start += start;
                    return Some((start, header));
                }
            }
        }
        search = start + 2;
    }
    None
}

/// Finds an unfinished `[[DOCUMENT` / `[[ARTIFACT` marker (no `]]` yet) anywhere
/// on the line, so raw markup is hidden while the opening tag streams in.
fn find_partial_header(line: &str) -> Option<usize> {
    let leading = line.len() - line.trim_start_matches(' ').len();
    let lower = line.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] != b'[' || bytes.get(i + 1) != Some(&b'[') {
            continue;
        }
        let at_line_start = line[..i].trim().is_empty();
        if at_line_start && leading > 3 {
            continue;
        }
        let ticks = line[..i].bytes().filter(|b| *b == b'`').count();
        if ticks % 2 == 1 {
            continue;
        }
        let rest = &lower[i..];
        for kw in ["[[document", "[[artifact"] {
            if !rest.starts_with(kw) {
                continue;
            }
            let after = rest.as_bytes().get(kw.len()).copied();
            let ok_next = matches!(after, None | Some(b' ') | Some(b'\t') | Some(b']'));
            if ok_next && !rest.contains("]]") {
                return Some(i);
            }
        }
    }
    None
}

fn parse_attrs(src: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' {
            i += 1;
        }
        if i == key_start {
            i += 1;
            continue;
        }
        let key: String = chars[key_start..i].iter().collect::<String>().to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != quote {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                    }
                    value.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            } else {
                let val_start = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                value = chars[val_start..i].iter().collect();
            }
        }
        if !key.is_empty() && !value.is_empty() {
            out.insert(key, value);
        }
    }
    out
}

/// Finds `[[/KEYWORD]]` (case-insensitive) after `from`; returns
/// `(start_of_closing_tag, byte_after_closing_tag)`.
fn find_closing(src: &str, from: usize, keyword: &str) -> Option<(usize, usize)> {
    let tag = format!("[[/{keyword}]]");
    let bytes = src.as_bytes();
    let tag_bytes = tag.as_bytes();
    let hay = &bytes[from.min(bytes.len())..];
    if tag_bytes.len() > hay.len() {
        return None;
    }
    for i in 0..=hay.len() - tag_bytes.len() {
        if hay[i..i + tag_bytes.len()].eq_ignore_ascii_case(tag_bytes) {
            let start = from + i;
            return Some((start, start + tag_bytes.len()));
        }
    }
    None
}

fn pending_title(h: &ExplicitHeader) -> String {
    h.attrs
        .get("title")
        .map(|t| clean_title(t))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| match pending_kind(h) {
            ArtifactKind::Spreadsheet => "Spreadsheet".into(),
            ArtifactKind::Chart => "Chart".into(),
            ArtifactKind::Code => "Code".into(),
            ArtifactKind::Svg => "SVG graphic".into(),
            ArtifactKind::Web => "Web page".into(),
            ArtifactKind::Mermaid => "Diagram".into(),
            ArtifactKind::React => "React component".into(),
            ArtifactKind::Document => "Document".into(),
        })
}

fn pending_kind(h: &ExplicitHeader) -> ArtifactKind {
    let raw = h
        .attrs
        .get("kind")
        .or_else(|| h.attrs.get("type"))
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match raw.as_str() {
        "doc" | "document" | "markdown" | "md" => ArtifactKind::Document,
        "sheet" | "spreadsheet" | "csv" | "tsv" => ArtifactKind::Spreadsheet,
        "graph" | "chart" => ArtifactKind::Chart,
        "code" => ArtifactKind::Code,
        "preview" | "html" | "web" | "page" => ArtifactKind::Web,
        "svg" => ArtifactKind::Svg,
        "mermaid" | "diagram" => ArtifactKind::Mermaid,
        "react" | "jsx" | "tsx" => ArtifactKind::React,
        _ if h.keyword == "document" => ArtifactKind::Document,
        _ => ArtifactKind::Code,
    }
}

// ---------------------------------------------------------------------------
// Artifact construction
// ---------------------------------------------------------------------------

fn artifact_from_explicit(h: &ExplicitHeader, body: &str) -> Artifact {
    let title = h.attrs.get("title").map(String::as_str);
    let lang_attr = h
        .attrs
        .get("language")
        .or_else(|| h.attrs.get("lang"))
        .map(String::as_str);
    let kind = h
        .attrs
        .get("kind")
        .or_else(|| h.attrs.get("type"))
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match kind.as_str() {
        "doc" | "document" | "markdown" | "md" => build_doc(body, title),
        "sheet" | "spreadsheet" | "csv" | "tsv" => build_sheet(body, title, if kind == "tsv" { Some("tsv") } else { None }),
        "graph" | "chart" => build_chart(body, title, lang_attr),
        "code" => build_code(lang_attr.map(normalize_lang).unwrap_or_else(|| guess_language(body)), body, title),
        "preview" | "html" | "web" | "page" => build_web_or_svg(body, title, lang_attr),
        "svg" => build_svg(body, title),
        "mermaid" | "diagram" => build_mermaid(body, title),
        "react" | "jsx" | "tsx" => build_react(if kind == "tsx" { "tsx" } else if kind == "jsx" { "jsx" } else { "jsx" }, body, title),
        "" => {
            // Legacy `[[ARTIFACT]]` without a type: let the content decide.
            if looks_like_svg(body) {
                build_svg(body, title)
            } else if looks_like_html(body) {
                build_web_or_svg(body, title, lang_attr)
            } else if body.trim_start().starts_with('{') && serde_json::from_str::<serde_json::Value>(body).is_ok() {
                build_code("json".to_string(), body, title)
            } else {
                build_code(lang_attr.map(normalize_lang).unwrap_or_else(|| guess_language(body)), body, title)
            }
        }
        _ => build_code(lang_attr.map(normalize_lang).unwrap_or_else(|| guess_language(body)), body, title),
    }
}

/// Decides whether a fenced block deserves to become an artifact. Small
/// snippets stay inline; pages, diagrams, charts, spreadsheets and substantial
/// code become cards.
pub fn artifact_from_fence(raw_lang: &str, content: &str, title: Option<&str>) -> Option<Artifact> {
    let lang = normalize_lang(raw_lang);
    let content = content.trim_matches('\n');
    if content.trim().is_empty() {
        return None;
    }
    let non_empty = content.lines().filter(|l| !l.trim().is_empty()).count();
    let chars = content.chars().count();
    let lower = content.to_ascii_lowercase();
    match lang.as_str() {
        "html" => {
            if non_empty >= 2 || lower.contains("<html") || lower.contains("<!doctype") {
                Some(build_web(content, title))
            } else {
                None
            }
        }
        "svg" if lower.contains("<svg") => Some(build_svg(content, title)),
        "mermaid" if non_empty >= 2 => Some(build_mermaid(content, title)),
        // JSON that doesn't parse stays a code block in the reply.
        "chart" if serde_json::from_str::<serde_json::Value>(content).is_ok() => Some(build_chart(content, title, None)),
        "csv" | "tsv" if non_empty >= 2 => Some(build_sheet(content, title, Some(&lang))),
        "markdown" if non_empty >= 10 || chars >= 520 => Some(build_doc(content, title)),
        "jsx" | "tsx" | "react" => {
            let lang = if lang == "tsx" { "tsx" } else { "jsx" };
            if non_empty >= 8
                || (non_empty >= 5 && (lower.contains("export default") || lower.contains("return (") || lower.contains("return(")))
            {
                Some(build_react(lang, content, title))
            } else {
                None
            }
        }
        _ if is_code_lang(&lang) => {
            if non_empty >= 14 || (non_empty >= 10 && chars >= 460) || (non_empty >= 7 && chars >= 700) {
                Some(build_code(lang.clone(), content, title))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_code_lang(lang: &str) -> bool {
    matches!(
        lang,
        "javascript"
            | "typescript"
            | "python"
            | "rust"
            | "go"
            | "java"
            | "kotlin"
            | "swift"
            | "c"
            | "cpp"
            | "csharp"
            | "ruby"
            | "php"
            | "css"
            | "scss"
            | "less"
            | "json"
            | "yaml"
            | "xml"
            | "sql"
            | "bash"
            | "powershell"
            | "dart"
            | "scala"
            | "lua"
            | "r"
            | "perl"
            | "elixir"
            | "haskell"
            | "zig"
            | "toml"
            | "dockerfile"
            | "graphql"
    )
}

fn build_doc(body: &str, title: Option<&str>) -> Artifact {
    let content = body.trim_matches('\n').trim().to_string();
    let display = title
        .map(clean_title)
        .filter(|t| !t.is_empty())
        .or_else(|| first_heading(&content))
        .unwrap_or_else(|| "Document".into());
    let filename = format!("{}.md", file_slug(&display, "document"));
    Artifact { title: display, kind: ArtifactKind::Document, language: "markdown".into(), content, filename }
}

fn build_sheet(body: &str, title: Option<&str>, lang_hint: Option<&str>) -> Artifact {
    let content = body.trim_matches('\n').trim_end().to_string();
    let has_tab = content.lines().any(|l| l.contains('\t'));
    let delim_lang = match lang_hint {
        Some("tsv") => "tsv",
        Some("csv") => "csv",
        _ if has_tab && !content.lines().next().unwrap_or("").contains(',') => "tsv",
        _ => "csv",
    };
    // A tab-separated sheet with commas in its cells must not be parsed as CSV.
    let language = if delim_lang == "tsv" || (has_tab && content.lines().next().unwrap_or("").matches('\t').count() >= content.lines().next().unwrap_or("").matches(',').count()) {
        "tsv"
    } else {
        "csv"
    };
    let display = title
        .map(clean_title)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Spreadsheet".into());
    let ext = if language == "tsv" { "tsv" } else { "csv" };
    let filename = format!("{}.{ext}", file_slug(&display, "spreadsheet"));
    Artifact { title: display, kind: ArtifactKind::Spreadsheet, language: language.into(), content, filename }
}

fn build_chart(body: &str, title: Option<&str>, lang_hint: Option<&str>) -> Artifact {
    let content = body.trim().to_string();
    let parsed = serde_json::from_str::<serde_json::Value>(&content).ok();
    let chart_title = parsed.as_ref().and_then(|v| {
        v.get("title")
            .and_then(|t| t.as_str())
            .map(str::to_string)
            .or_else(|| {
                let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("bar");
                let mut chars = ty.chars();
                Some(match chars.next() {
                    Some(c) => format!("{} chart", c.to_uppercase().collect::<String>() + chars.as_str()),
                    None => "Chart".into(),
                })
            })
    });
    let display = title
        .map(clean_title)
        .filter(|t| !t.is_empty())
        .or(chart_title)
        .unwrap_or_else(|| "Chart".into());
    let filename = format!("{}.json", file_slug(&display, "chart"));
    Artifact {
        title: display,
        kind: ArtifactKind::Chart,
        language: lang_hint.map(normalize_lang).filter(|l| !l.is_empty()).unwrap_or_else(|| "json".into()),
        content,
        filename,
    }
}

fn build_mermaid(body: &str, title: Option<&str>) -> Artifact {
    let content = body.trim_matches('\n').trim().to_string();
    let display = title
        .map(clean_title)
        .filter(|t| !t.is_empty())
        .or_else(|| {
            content
                .lines()
                .find_map(|l| l.trim().strip_prefix("%% title:").map(|t| clean_title(t)))
                .filter(|t| !t.is_empty())
        })
        .unwrap_or_else(|| "Flow diagram".into());
    let filename = format!("{}.mmd", file_slug(&display, "diagram"));
    Artifact { title: display, kind: ArtifactKind::Mermaid, language: "mermaid".into(), content, filename }
}

fn build_web(body: &str, title: Option<&str>) -> Artifact {
    let content = body.trim().to_string();
    let html_title = html_title(&content);
    let display = title
        .map(clean_title)
        .filter(|t| !t.is_empty())
        .or(html_title)
        .unwrap_or_else(|| "Web page".into());
    let filename = if display.eq_ignore_ascii_case("Web page") || display.eq_ignore_ascii_case("HTML page") {
        "index.html".into()
    } else {
        format!("{}.html", file_slug(&display, "index"))
    };
    Artifact { title: display, kind: ArtifactKind::Web, language: "html".into(), content, filename }
}

fn build_svg(body: &str, title: Option<&str>) -> Artifact {
    let content = body.trim().to_string();
    let svg_title = tag_text(&content, "title").or_else(|| attr_value(&content, "aria-label"));
    let display = title
        .map(clean_title)
        .filter(|t| !t.is_empty())
        .or(svg_title)
        .unwrap_or_else(|| "SVG graphic".into());
    let filename = if display.eq_ignore_ascii_case("SVG graphic") {
        "graphic.svg".into()
    } else {
        format!("{}.svg", file_slug(&display, "graphic"))
    };
    Artifact { title: display, kind: ArtifactKind::Svg, language: "svg".into(), content, filename }
}

fn build_web_or_svg(body: &str, title: Option<&str>, lang_hint: Option<&str>) -> Artifact {
    let lang = lang_hint.map(normalize_lang).unwrap_or_default();
    if lang == "svg" || (looks_like_svg(body) && !looks_like_html(body)) {
        build_svg(body, title)
    } else {
        build_web(body, title)
    }
}

fn build_react(lang: &str, body: &str, title: Option<&str>) -> Artifact {
    let content = body.trim_matches('\n').trim().to_string();
    let (found, file) = code_title_and_file(lang, &content);
    let given = title.map(clean_title).filter(|t| !t.is_empty());
    let display = given.clone().unwrap_or(found);
    let filename = match given {
        Some(_) => format!("{}.{}", file_slug_keep_ext(&display), ext_for_lang(lang)),
        None => file,
    };
    Artifact { title: display, kind: ArtifactKind::React, language: lang.into(), content, filename }
}

fn build_code(lang: String, body: &str, title: Option<&str>) -> Artifact {
    let content = body.trim_matches('\n').trim_end().to_string();
    let lang = if lang.trim().is_empty() { "text".into() } else { normalize_lang(&lang) };
    let (found, file) = code_title_and_file(&lang, &content);
    let given = title.map(clean_title).filter(|t| !t.is_empty());
    let display = given.clone().unwrap_or(found);
    let filename = match given {
        Some(t) if t.contains('.') => file_slug_keep_ext(&t),
        Some(_) => format!("{}.{}", file_slug(&display, "snippet"), ext_for_lang(&lang)),
        None => file,
    };
    Artifact { title: display, kind: ArtifactKind::Code, language: lang, content, filename }
}

fn ext_for_lang(lang: &str) -> &'static str {
    match normalize_lang(lang).as_str() {
        "javascript" => "js",
        "typescript" => "ts",
        "jsx" => "jsx",
        "tsx" => "tsx",
        "python" => "py",
        "rust" => "rs",
        "go" => "go",
        "java" => "java",
        "kotlin" => "kt",
        "swift" => "swift",
        "c" => "c",
        "cpp" => "cpp",
        "csharp" => "cs",
        "ruby" => "rb",
        "php" => "php",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "json" => "json",
        "yaml" => "yaml",
        "xml" => "xml",
        "sql" => "sql",
        "bash" => "sh",
        "powershell" => "ps1",
        "dart" => "dart",
        "scala" => "scala",
        "lua" => "lua",
        "r" => "r",
        "perl" => "pl",
        "elixir" => "ex",
        "haskell" => "hs",
        "zig" => "zig",
        "toml" => "toml",
        "dockerfile" => "Dockerfile",
        "graphql" => "graphql",
        "svg" => "svg",
        "html" => "html",
        "markdown" => "md",
        "tsv" => "tsv",
        "csv" => "csv",
        "mermaid" => "mmd",
        _ => "txt",
    }
}

/// Default filename (and display title for code artifacts) derived from the
/// language and the first meaningful definition in the code.
fn code_title_and_file(lang: &str, code: &str) -> (String, String) {
    let ext = ext_for_lang(lang);
    let normalized = normalize_lang(lang);
    let name = match normalized.as_str() {
        "python" => find_after(code, &["class ", "def "]).filter(|n| n != "__init__").unwrap_or_else(|| "script".into()),
        "javascript" | "typescript" | "jsx" | "tsx" | "react" => find_after(code, &["function ", "const ", "class "])
            .unwrap_or_else(|| if normalized == "jsx" || normalized == "tsx" { "App".into() } else { "script".into() }),
        "rust" => find_after(code, &["fn "]).unwrap_or_else(|| "main".into()),
        "go" => "main".into(),
        "java" | "kotlin" | "csharp" | "swift" | "dart" | "scala" => find_after(code, &["class ", "struct ", "object "]).unwrap_or_else(|| "Main".into()),
        "c" | "cpp" => "main".into(),
        "css" | "scss" | "less" => "styles".into(),
        "json" => "data".into(),
        "yaml" | "toml" | "xml" => "config".into(),
        "sql" => "query".into(),
        "bash" | "powershell" => "script".into(),
        "dockerfile" => "Dockerfile".into(),
        "markdown" => "notes".into(),
        _ => "snippet".into(),
    };
    if normalized == "dockerfile" {
        return ("Dockerfile".into(), "Dockerfile".into());
    }
    let file = format!("{name}.{ext}");
    (file.clone(), file)
}

fn find_after(code: &str, needles: &[&str]) -> Option<String> {
    for needle in needles {
        for line in code.lines() {
            let mut trimmed = line.trim_start();
            // Peel common declaration modifiers so `pub async fn`, `export default
            // function` and `export const` all match the same needle.
            loop {
                let mut changed = false;
                for prefix in ["pub(crate) ", "pub ", "async ", "export ", "default "] {
                    if let Some(rest) = trimmed.strip_prefix(prefix) {
                        trimmed = rest.trim_start();
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
            if let Some(rest) = trimmed.strip_prefix(needle) {
                let ident: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect();
                if !ident.is_empty() && !is_reserved_ident(&ident) {
                    if *needle == "const " && !rest[ident.len()..].trim_start().starts_with('=') {
                        continue;
                    }
                    return Some(ident);
                }
            }
        }
    }
    None
}

fn is_reserved_ident(s: &str) -> bool {
    matches!(
        s,
        "function" | "class" | "const" | "let" | "var" | "return" | "new" | "if" | "for" | "while" | "await" | "async" | "export" | "default"
    )
}

fn guess_language(body: &str) -> String {
    let t = body.trim_start();
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        "html".into()
    } else if lower.starts_with("<svg") {
        "svg".into()
    } else if lower.starts_with('{') || lower.starts_with('[') {
        if serde_json::from_str::<serde_json::Value>(t).is_ok() {
            "json".into()
        } else {
            "text".into()
        }
    } else if t.lines().any(|l| l.trim_start().starts_with("def ") || l.trim_start().starts_with("import ") || l.trim_start().starts_with("from ")) && t.contains(':') {
        "python".into()
    } else if t.contains("function ") || t.contains("=>") || t.contains("console.log(") {
        "javascript".into()
    } else if t.lines().any(|l| l.trim_start().starts_with("fn ") || l.trim_start().starts_with("use ")) {
        "rust".into()
    } else if lower.contains("select ") && lower.contains(" from ") {
        "sql".into()
    } else {
        "text".into()
    }
}

fn looks_like_svg(body: &str) -> bool {
    let l = body.trim_start().to_ascii_lowercase();
    l.starts_with("<svg") || (l.starts_with("<?xml") && l.contains("<svg"))
}

fn looks_like_html(body: &str) -> bool {
    let l = body.trim_start().to_ascii_lowercase();
    l.starts_with("<!doctype html") || l.starts_with("<html") || l.starts_with("<head") || l.starts_with("<body") || l.starts_with("<div")
}

fn clean_title(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    let cleaned: String = trimmed
        .chars()
        .map(|c| if c.is_control() { ' ' } else if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(80).collect::<String>().trim().to_string()
}

fn file_slug(title: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in title.chars() {
        if c == '\'' || c == '’' {
            // Apostrophes are dropped, not turned into dashes: "Tonight's Plan"
            // becomes "tonights-plan", not "tonight-s-plan".
            continue;
        }
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out.trim_matches('-').chars().take(60).collect::<String>();
    if out.is_empty() { fallback.to_string() } else { out }
}

fn file_slug_keep_ext(title: &str) -> String {
    let cleaned = clean_title(title).replace(' ', "-");
    let cleaned = cleaned.trim_matches('-').chars().take(70).collect::<String>();
    if cleaned.contains('.') && !cleaned.starts_with('.') {
        cleaned
    } else {
        cleaned
    }
}

fn first_heading(md: &str) -> Option<String> {
    for line in md.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("# ") {
            let title = clean_title(rest);
            if !title.is_empty() {
                return Some(title);
            }
        }
    }
    None
}

fn html_title(html: &str) -> Option<String> {
    let t = tag_text(html, "title")?;
    let t = decode_basic_entities(&t);
    let t = clean_title(&t);
    if t.is_empty() { None } else { Some(t) }
}

fn tag_text(src: &str, tag: &str) -> Option<String> {
    let lower = src.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = lower.find(&open)?;
    let after_open = lower[start..].find('>')? + start + 1;
    let end = lower[after_open..].find(&close)? + after_open;
    let text = src[after_open..end].trim();
    if text.is_empty() { None } else { Some(text.chars().take(80).collect()) }
}

fn attr_value(src: &str, attr: &str) -> Option<String> {
    let lower = src.to_ascii_lowercase();
    let needle = format!("{attr}=");
    let mut idx = 0usize;
    let bytes = lower.as_bytes();
    let needle_bytes = needle.as_bytes();
    while idx + needle_bytes.len() <= bytes.len() {
        if &bytes[idx..idx + needle_bytes.len()] == needle_bytes {
            let mut j = idx + needle_bytes.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                let quote = bytes[j];
                let start = j + 1;
                let end = src[start..].bytes().position(|b| b == quote).map(|p| start + p)?;
                let value = clean_title(&decode_basic_entities(&src[start..end]));
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
        idx += 1;
    }
    None
}

fn decode_basic_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_document_block_becomes_artifact_between_prose() {
        let src = "All checks passed — full write-up in the sidebar.\n\n[[DOCUMENT kind=doc title=\"Feature Test Results\"]]\n# Results\n\n| A | B |\n|---|---|\n| 1 | 2 |\n[[/DOCUMENT]]\n\nEverything worked in the end.";
        let segs = split_message(src);
        assert_eq!(segs.len(), 3, "{segs:?}");
        assert!(matches!(&segs[0], MessageSegment::Markdown(t) if t.starts_with("All checks passed")));
        match &segs[1] {
            MessageSegment::Artifact { artifact, index } => {
                assert_eq!(*index, 0);
                assert_eq!(artifact.kind, ArtifactKind::Document);
                assert_eq!(artifact.title, "Feature Test Results");
                assert_eq!(artifact.filename, "feature-test-results.md");
                assert!(artifact.content.starts_with("# Results"));
                assert!(!artifact.content.contains("[[/DOCUMENT]]"));
            }
            other => panic!("expected artifact, got {other:?}"),
        }
        assert!(matches!(&segs[2], MessageSegment::Markdown(t) if t.starts_with("Everything worked")));
    }

    #[test]
    fn legacy_artifact_tags_still_work() {
        let src = "[[ARTIFACT type=\"html\" title=\"Counter\"]]\n<!doctype html><html><body><button>+1</button></body></html>\n[[/ARTIFACT]]";
        let segs = split_message(src);
        assert_eq!(segs.len(), 1);
        match &segs[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Web);
                assert_eq!(artifact.title, "Counter");
                assert_eq!(artifact.filename, "counter.html");
            }
            other => panic!("expected artifact, got {other:?}"),
        }
    }

    #[test]
    fn unclosed_explicit_block_is_pending_and_hidden() {
        let src = "Intro line.\n\n[[DOCUMENT kind=doc title=\"Draft\"]]\n# Draft\n\nStill writing";
        let (segs, pending) = split_streaming(src);
        assert_eq!(segs.len(), 1);
        let pending = pending.expect("pending block");
        assert_eq!(pending.title, "Draft");
        assert_eq!(pending.kind, ArtifactKind::Document);
        let (visible, pending2) = strip_pending_block(src);
        assert_eq!(visible.trim(), "Intro line.");
        assert!(pending2.is_some());
    }

    #[test]
    fn html_fence_becomes_web_artifact_and_small_snippet_stays_inline() {
        let html = "Here you go:\n\n```html\n<!doctype html>\n<html><head><title>Budget Planner</title></head><body><h1>Plan</h1></body></html>\n```\n\nOpen it to try it.";
        let segs = split_message(html);
        assert_eq!(segs.len(), 3);
        match &segs[1] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Web);
                assert_eq!(artifact.title, "Budget Planner");
                assert_eq!(artifact.filename, "budget-planner.html");
            }
            other => panic!("expected web artifact, got {other:?}"),
        }
        let snippet = "Use this:\n\n```js\nconst x = 1;\n```\n";
        let segs = split_message(snippet);
        assert_eq!(segs.len(), 1);
        assert!(matches!(&segs[0], MessageSegment::Markdown(t) if t.contains("```js")));
    }

    #[test]
    fn substantial_python_fence_becomes_code_artifact() {
        let code = (1..=16).map(|i| format!("def step_{i}(value):\n    return value + {i}\n")).collect::<Vec<_>>().join("\n");
        let src = format!("Try this module:\n\n```python\n{code}\n```\n");
        let segs = split_message(&src);
        assert_eq!(segs.len(), 2);
        match &segs[1] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Code);
                assert_eq!(artifact.language, "python");
                assert_eq!(artifact.filename, "step_1.py");
                assert_eq!(artifact.title, "step_1.py");
            }
            other => panic!("expected code artifact, got {other:?}"),
        }
    }

    #[test]
    fn chart_and_mermaid_and_sheet_fences_become_artifacts() {
        let src = "```chart\n{\"type\":\"bar\",\"x\":\"item\",\"series\":[\"usd\"],\"data\":[{\"item\":\"Rent\",\"usd\":1450},{\"item\":\"Food\",\"usd\":500}]}\n```\n\n```mermaid\ngraph TD\n  A[Start] --> B[Finish]\n```\n\n```tsv\nMonth\tSpend\nJan\t120\nFeb\t140\n```";
        let segs = split_message(src);
        let kinds: Vec<_> = segs
            .iter()
            .filter_map(|s| match s {
                MessageSegment::Artifact { artifact, .. } => Some((artifact.kind, artifact.title.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(kinds.len(), 3, "{kinds:?}");
        assert_eq!(kinds[0].0, ArtifactKind::Chart);
        assert_eq!(kinds[1].0, ArtifactKind::Mermaid);
        assert_eq!(kinds[2].0, ArtifactKind::Spreadsheet);
    }

    #[test]
    fn explicit_blocks_inside_code_fences_are_not_parsed() {
        let src = "```markdown\n[[DOCUMENT kind=doc title=\"Not real\"]]\nhello\n[[/DOCUMENT]]\n```";
        let segs = split_message(src);
        // Small markdown block: stays inline, never a document artifact.
        assert_eq!(segs.len(), 1);
        assert!(matches!(&segs[0], MessageSegment::Markdown(t) if t.contains("[[DOCUMENT")));
    }

    #[test]
    fn explicit_sheet_chart_preview_and_code_blocks() {
        let sheet = "[[DOCUMENT kind=sheet title=\"Q4 Budget\"]]\nItem\tBudget\nRent\t1400\nTravel\t600\n[[/DOCUMENT]]";
        match &split_message(sheet)[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Spreadsheet);
                assert_eq!(artifact.language, "tsv");
                assert_eq!(artifact.filename, "q4-budget.tsv");
            }
            other => panic!("expected sheet, got {other:?}"),
        }
        let chart = "[[DOCUMENT kind=graph title=\"Spend by team\"]]\n{\"type\":\"bar\",\"x\":\"team\",\"series\":[\"usd\"],\"data\":[{\"team\":\"Ops\",\"usd\":120},{\"team\":\"Design\",\"usd\":80}]}\n[[/DOCUMENT]]";
        match &split_message(chart)[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Chart);
                assert_eq!(artifact.title, "Spend by team");
                assert_eq!(artifact.filename, "spend-by-team.json");
            }
            other => panic!("expected chart, got {other:?}"),
        }
        let svg = "[[DOCUMENT kind=preview title=\"Badge\"]]\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"4\"/></svg>\n[[/DOCUMENT]]";
        match &split_message(svg)[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Svg);
                assert_eq!(artifact.filename, "badge.svg");
            }
            other => panic!("expected svg, got {other:?}"),
        }
        let page = "[[DOCUMENT kind=preview title=\"Pricing page\"]]\n<section><h1>Plans</h1><p>Simple pricing</p></section>\n[[/DOCUMENT]]";
        match &split_message(page)[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Web);
                assert_eq!(artifact.filename, "pricing-page.html");
            }
            other => panic!("expected web page, got {other:?}"),
        }
        let code = "[[DOCUMENT kind=code language=python title=\"scraper.py\"]]\ndef run():\n    return 1\n[[/DOCUMENT]]";
        match &split_message(code)[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Code);
                assert_eq!(artifact.language, "python");
                assert_eq!(artifact.filename, "scraper.py");
            }
            other => panic!("expected code, got {other:?}"),
        }
    }

    #[test]
    fn quoted_attrs_from_the_native_tool_parse() {
        // Exactly what the backend `create_artifact` tool emits.
        let html = "[[DOCUMENT kind=\"preview\" title=\"Focus Timer\" language=\"html\"]]\n<!doctype html>\n<html><head><title>Focus Timer</title></head><body><h1>25:00</h1></body></html>\n[[/DOCUMENT]]\n\nYour Focus Timer is ready in the side panel.";
        let segs = split_message(html);
        assert_eq!(segs.len(), 2, "{segs:?}");
        match &segs[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Web);
                assert_eq!(artifact.title, "Focus Timer");
                assert_eq!(artifact.filename, "focus-timer.html");
                assert_eq!(artifact.language, "html");
                assert!(artifact.content.starts_with("<!doctype html>"));
            }
            other => panic!("expected web artifact, got {other:?}"),
        }
        assert!(matches!(&segs[1], MessageSegment::Markdown(t) if t.starts_with("Your Focus Timer")));

        let svg = "[[DOCUMENT kind=\"preview\" title=\"Badge\" language=\"svg\"]]\n<svg viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"4\"/></svg>\n[[/DOCUMENT]]";
        match &split_message(svg)[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Svg);
                assert_eq!(artifact.filename, "badge.svg");
            }
            other => panic!("expected svg artifact, got {other:?}"),
        }

        let diagram = "[[DOCUMENT kind=\"diagram\" title=\"Onboarding\"]]\ngraph TD\n  A[Start] --> B[Ship]\n[[/DOCUMENT]]";
        match &split_message(diagram)[0] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.kind, ArtifactKind::Mermaid);
                assert_eq!(artifact.title, "Onboarding");
                assert_eq!(artifact.filename, "onboarding.mmd");
            }
            other => panic!("expected diagram artifact, got {other:?}"),
        }
    }

    #[test]
    fn indented_markers_and_apostrophe_slugs() {
        let src = "Before\n\n  [[DOCUMENT kind=doc title=\"Tonight's Plan\"]]\nBody\n[[/DOCUMENT]]\nAfter";
        let segs = split_message(src);
        assert_eq!(segs.len(), 3, "{segs:?}");
        match &segs[1] {
            MessageSegment::Artifact { artifact, .. } => {
                assert_eq!(artifact.title, "Tonight's Plan");
                assert_eq!(artifact.filename, "tonights-plan.md");
                assert_eq!(artifact.content, "Body");
            }
            other => panic!("expected doc, got {other:?}"),
        }
        assert!(matches!(&segs[2], MessageSegment::Markdown(t) if t == "After"));
    }

    #[test]
    fn marker_glued_to_prose_on_the_same_line_becomes_artifact() {
        // Reproduces a live reply where the text before the tool's canonical
        // block and the block itself ended up on the same line.
        let src = "I'll build an interactive data explorer you can sort and filter.[[DOCUMENT kind=\"preview\" title=\"Interactive Graph — Monthly Revenue by Channel\" language=\"html\"]]\n<!DOCTYPE html>\n<html><body><h1>Revenue by channel</h1></body></html>\n[[/DOCUMENT]]\n\nHere's an interactive channel graph: sort by value or name, filter by deal type.";
        let segs = split_message(src);
        assert_eq!(segs.len(), 3, "{segs:?}");
        assert!(matches!(
            &segs[0],
            MessageSegment::Markdown(t) if t == "I'll build an interactive data explorer you can sort and filter."
        ));
        match &segs[1] {
            MessageSegment::Artifact { artifact, index } => {
                assert_eq!(*index, 0);
                assert_eq!(artifact.kind, ArtifactKind::Web);
                assert_eq!(artifact.title, "Interactive Graph — Monthly Revenue by Channel");
                assert_eq!(artifact.language, "html");
                assert_eq!(artifact.filename, "interactive-graph-monthly-revenue-by-channel.html");
                assert!(artifact.content.starts_with("<!DOCTYPE html>"));
                assert!(!artifact.content.contains("[[/DOCUMENT]]"));
            }
            other => panic!("expected web artifact, got {other:?}"),
        }
        assert!(matches!(&segs[2], MessageSegment::Markdown(t) if t.starts_with("Here's an interactive")));
    }

    #[test]
    fn glued_marker_while_streaming_is_pending_and_prefix_stays_visible() {
        let src = "I'll build that for you.[[DOCUMENT kind=\"preview\" title=\"Interactive Graph\" language=\"html\"]]\n<!DOCTYPE html><html><body>";
        let (segs, pending) = split_streaming(src);
        assert_eq!(segs.len(), 1, "{segs:?}");
        assert!(matches!(&segs[0], MessageSegment::Markdown(t) if t == "I'll build that for you."));
        let pending = pending.expect("pending block");
        assert_eq!(pending.title, "Interactive Graph");
        assert_eq!(pending.kind, ArtifactKind::Web);

        let (visible, pending2) = strip_pending_block(src);
        assert_eq!(visible.trim(), "I'll build that for you.");
        assert!(pending2.is_some());

        // Partially-streamed opening tag after prose is hidden too.
        let partial = "Working on it. [[DOCUMENT kind=\"preview\" tit";
        let (segs, pending) = split_streaming(partial);
        assert_eq!(segs.len(), 1);
        assert!(matches!(&segs[0], MessageSegment::Markdown(t) if t == "Working on it."));
        assert!(pending.is_some());
        let (visible, p2) = strip_pending_block(partial);
        assert_eq!(visible.trim(), "Working on it.");
        assert!(p2.is_some());
    }

    #[test]
    fn marker_inside_inline_code_stays_markdown() {
        let src = "Write `[[DOCUMENT kind=doc title=\"X\"]]` to make a document, or mention `[[DOCUMENT` in prose.";
        let segs = split_message(src);
        assert_eq!(segs.len(), 1, "{segs:?}");
        assert!(matches!(&segs[0], MessageSegment::Markdown(t) if t.starts_with("Write `[[DOCUMENT")));
    }

    #[test]
    fn edge_cases_without_artifacts_round_trip() {
        let src = "Plain answer with **bold** text and a short list:\n\n- one\n- two";
        let segs = split_message(src);
        assert_eq!(segs, vec![MessageSegment::Markdown(src.to_string())]);
    }
}
