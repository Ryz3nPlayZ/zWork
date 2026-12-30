//! `create_artifact`: a real native tool call for rich chat artifacts
//! (Claude/ChatGPT-style pages, documents, spreadsheets, charts, diagrams and
//! code) in the local sidecar.
//!
//! The call is declared to the model like any other tool. When it runs it
//! appends one canonical `[[DOCUMENT …]] … [[/DOCUMENT]]` block to the
//! assistant message and streams that block as a normal delta, so:
//!   * the desktop UI renders an artifact card immediately and persists it
//!     with the rest of the message (no separate storage needed), and
//!   * reloaded chats keep their artifact cards.
//!
//! Rollout is gated to the model families that currently handle this tool
//! reliably: OpenCode (opencode / opencode-go) and Claude (Claude models via
//! Anthropic credentials, local Claude credentials, custom Claude endpoints or
//! a router alias containing "claude"). Other models keep the older prompt-only
//! `[[DOCUMENT]]` / fenced-block behaviour.

use serde_json::{json, Value};

pub const TOOL_NAME: &str = "create_artifact";
pub const MAX_CONTENT_CHARS: usize = 240_000;

pub const DESCRIPTION: &str = "Create a rich artifact in the chat (like a Claude or ChatGPT artifact): \
an interactive web page (preview), SVG, Markdown document (doc), spreadsheet (sheet), chart (graph), Mermaid diagram \
(diagram), or complete code file (code). Call this whenever the result is a deliverable the user will read, run or \
keep working on; put the COMPLETE content in the tool call instead of writing it in chat. The artifact appears to \
the user immediately (preview pages are embedded live and bare in chat: no header/frame/Open button; they must look \
clean and support zWork light and dark themes via the --zwork-* CSS variables, light-dark(), or prefers-color-scheme). \
After it succeeds, reply in at most two short sentences about what you made; never repeat the artifact body in chat. \
Do not use this for Word/Excel/PowerPoint/PDF files on disk — use the file tools for real files.";

pub fn parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "kind": {
                "type": "string",
                "enum": ["doc", "sheet", "graph", "diagram", "code", "preview"],
                "description": "doc = Markdown document; sheet = tab-separated rows (header first); graph = chart JSON with type bar|line|area|donut, x key, series keys and data; diagram = Mermaid source; code = complete runnable source; preview = self-contained HTML page (or SVG with language='svg')."
            },
            "title": {
                "type": "string",
                "description": "Short human title shown on the artifact card, e.g. 'Vesper Dashboard' or 'Q4 Budget'."
            },
            "content": {
                "type": "string",
                "description": "The complete artifact body. Never truncate or use placeholders like '...'. For doc: Markdown. For sheet: tab-separated rows with a header row. For graph: JSON like {\"type\":\"bar\",\"title\":\"Q4 spending\",\"x\":\"item\",\"series\":[\"usd\"],\"data\":[{\"item\":\"Rent\",\"usd\":1450}]}. For diagram: Mermaid like 'graph TD\\n  A[Start] --> B[End]'. For preview: one self-contained HTML file with inline CSS/JS (no build step, no local file reads). For code: full source."
            },
            "language": {
                "type": "string",
                "description": "Optional. For code: python, javascript, typescript, jsx, tsx, rust, go, sql, bash, css, json, etc. For preview: html or svg. Other kinds can omit it."
            }
        },
        "required": ["kind", "title", "content"]
    })
}

/// System-prompt section used in place of the prompt-only block/fence
/// instructions whenever `create_artifact` is offered to the model.
pub const SYSTEM_PROMPT_SECTION: &str = "\
## Artifacts — use the `create_artifact` tool

Some answers should be real artifacts the user can open, read and keep working on, not a wall of text or raw code in chat. When a deliverable is an interactive page, SVG, document, spreadsheet, chart, diagram or substantial code file, call `create_artifact` with the complete content. The artifact appears as a card in the chat immediately.

- `preview` — one clean, self-contained HTML page with inline CSS/JS (a calculator, dashboard, landing page, small app). It is embedded live and bare in the chat: no header, outer frame, fake browser bar, or Open button. It sits directly on zWork's chat surface, so keep `html, body` on `var(--zwork-bg)` and do not wrap the whole page in a decorative card, panel, or outer padding box. Give it its own visible heading. Use `language: \"svg\"` for a standalone SVG.
- `doc` — a Markdown document (report, plan, brief, checklist).
- `sheet` — tab-separated rows with a header row (budget, tracker, comparison table).
- `graph` — chart JSON using real figures: `{\"type\":\"bar|line|area|donut\",\"title\":\"…\",\"x\":\"label key\",\"series\":[\"value key\"],\"data\":[{…}]}`.
- `diagram` — Mermaid source (`graph TD`, `flowchart LR`, `sequenceDiagram`, …), 12 boxes max, short labels.
- `code` — a complete, runnable script or file, with `language` set (python, javascript, typescript, jsx, tsx, rust, go, sql, …).

Rules:
1. Put the whole deliverable in the `content` argument of the tool call in ONE call, right away. Do not wrap it in code fences or write `[[DOCUMENT]]` tags by hand. Never build or test a chat artifact through bash, `write`/file tools, a dev server, headless Edge/Chrome, screenshots or Playwright: `create_artifact` renders it live in the chat for the user. Keep it compact and polished rather than sprawling.
2. Do not paste the artifact body into your chat reply afterwards. After the tool succeeds, reply with at most two short sentences: what it is and how to use it (or offer one next step). Do not mention the tool name or its arguments.
3. Use artifacts when the content is an editable deliverable. Short snippets, simple explanations, browser tasks, file operations and casual answers stay in normal chat.
4. Real Word, Excel, PowerPoint or PDF files the user asked to save still go on disk through the normal file tools, never through `create_artifact`.
5. A reply may create more than one artifact when the user asked for several deliverables. For options the user picks between, or key numbers, keep the existing `\u{0060}\u{0060}\u{0060}ui` cards in chat; inline math uses `$$…$$`.
6. Never say \"artifact\" if the user's own wording uses a plainer term like \"document\", \"page\" or \"spreadsheet\"—match them. Say it is ready in the side panel.
7. Preview pages must look right in BOTH zWork light and dark themes. zWork injects these CSS custom properties on `:root` before your styles and updates them live when the theme changes:
   `--zwork-bg`, `--zwork-surface`, `--zwork-surface-2`, `--zwork-ink`, `--zwork-ink-soft`, `--zwork-ink-muted`, `--zwork-ink-faint`, `--zwork-line`, `--zwork-line-soft`, `--zwork-line-strong`, `--zwork-accent`.
   `--zwork-bg` is zWork's chat paper color (it already equals the surface the artifact sits on). Keep `html, body` background on `var(--zwork-bg)` so the page blends seamlessly into the conversation — no visible box, outer card, or border around the whole page. Use the surface/line tokens only for real interface elements inside the page (controls, rows, swatches, tables, small stat blocks). Add one restrained brand accent that has good contrast in both themes. Never hard-code a single-theme palette for the whole page.
8. Preview polish: design for roughly 620–760px wide and fluid down to 360px, keeping essential content within about 640px of height where practical. Use a clean system-ui font stack, generous spacing, one clear heading, real working controls with hover/focus/active states, and no filler. The page should read as one uncluttered composition placed directly on the chat surface — no outer wrapper panel/card, title strip, fake browser chrome, or \"Open\" controls.";

/// Visual house style for chat artifacts: the clean, full-bleed data-dashboard
/// look (title + muted subtitle, rounded gradient data rows, tabular values,
/// minimal pill controls, legend + quiet footnote) that users prefer.
pub const HOUSE_STYLE: &str = "\
### House visual style for artifacts (default look — use it unless the user asks for something else)

Prefer this polished, data-dashboard style for preview pages, charts and visualizers — it is the look users like most:

- Full-bleed composition placed directly on `var(--zwork-bg)`: no outer card, no border box, no browser chrome/header bar. Center a single column about 700–740px wide with ~20px padding; left-align the title.
- Header: one crisp title (20–24px, weight 650–700, slight negative letter-spacing) and a single muted subtitle line (12.5–13px, `--zwork-ink-muted`), then the content immediately.
- Data rows (the signature look): a fixed label column on the left (bold ticker/title ~13px + smaller muted name beside or below), a wide rounded pill track (`--zwork-surface-2`, radius 6–8px, height 22–26px) with a gradient fill bar whose width animates in, and a right-aligned tabular value column (`--zwork-ink-soft`, `font-variant-numeric: tabular-nums`). Use soft horizontal gradient fills: in dark theme near-white → periwinkle → blue (e.g. `linear-gradient(90deg, #f4f6ff 0%, #93a8ff 45%, #4f7cff 100%)`), in light theme a slightly deeper blue/indigo gradient. Use a restrained palette (blue #4f7cff, teal #2dd4bf, amber #f5b942, rose #fb7185) for multi-series. Keep the unfilled track visible in both themes.
- Controls: minimal pill buttons or segmented chips (e.g. `Sort: market cap`), chip rows with small colored dots for legends/filters, soft hover/active states, 0.6–0.8s `cubic-bezier(.2,.7,.2,1)` width/height transitions, click-to-highlight or tooltips for exact values. No bulky forms.
- Typography & spacing: system-ui; 12–14px body, 10.5–12px captions; strong weight contrast (650 labels vs 450 values); comfortable row gaps (8–12px); whitespace over boxes. Use subtle 1px `--zwork-line` borders only where needed.
- Footer: compact legend of colored dots + labels on the left, a quiet one-line footnote (10.5–11px, `--zwork-ink-faint`/muted) below the controls.
- Theme-aware always: text/lines/surfaces from `--zwork-*` tokens; gradients and accent colors chosen so bars/labels stay readable against both `light-dark(#f2f0e8, #161618)` backgrounds. Never a one-theme hard-coded palette.
- Realistic sample data with compact number formatting ($2.1T, $420B, 72%, +3.1%) and an honest footnote when data is illustrative.
- Avoid: outer wrapper cards/frames, fake browser bars/\"Open\" buttons, heavy neon/glows, rainbow gradients, giant hero typography, lorem ipsum, emoji clutter, dense tables with heavy gridlines.";

/// Short per-turn reminder placed in `<zwork-context>`.
pub const TURN_NOTE: &str = "For an editable deliverable this turn (page, SVG, Markdown document, spreadsheet, chart, Mermaid diagram or complete code file), call the `create_artifact` tool instead of typing the body in chat. Follow the house visual style from the Artifacts section by default (full-bleed on --zwork-bg, crisp title + muted subtitle, rounded gradient data rows/bars, tabular values, minimal pill controls, legend + quiet footnote). Preview pages must be clean, theme-aware (use the `--zwork-*` variables or `light-dark()` / `prefers-color-scheme` so they adapt to zWork's light and dark themes), responsive, and free of any outer header/Open chrome. After it succeeds, keep your reply to a sentence or two.";

/// Strong per-turn directive for messages that clearly ask for a visual
/// deliverable ("make a visualizer of a graph", "build a pomodoro timer", ...).
/// The turn is run with `create_artifact` as its only tool and low reasoning
/// effort so the artifact starts streaming immediately instead of turning
/// into minutes of reasoning and file/Playwright detours.
pub const ARTIFACT_TURN_NOTE: &str = "The user is asking for a visual deliverable, so build it as a chat artifact in THIS reply. \
Call `create_artifact` immediately as your first action, with the complete self-contained content in one call. \
Do NOT use bash, file tools, headless browsers, screenshots, Playwright or test scripts to create, preview or verify it — the chat renders artifacts live and interactively already. \
Keep planning brief, and keep the artifact compact and polished (roughly 150–450 lines of clean HTML/CSS/JS for a `preview` page; use `graph` JSON for charts, `diagram` Mermaid for diagrams, `svg` for SVG) rather than sprawling. \
Follow the house visual style from the Artifacts section: full-bleed on `--zwork-bg` with no outer card, bold title + muted subtitle, rounded pill tracks with soft white-to-blue gradient bars and tabular values for data, minimal pill/chip controls (sort, filters), a small dot legend and a quiet footnote. \
After the tool succeeds, reply in one or two short sentences.";

/// Pointers to real repos/files/disk tools stay on the normal agent path.
const ARTIFACT_EXCLUDES: &[&str] = &[
    "repo", "repository", "codebase", "existing code", "existing file", "in my project", "project folder",
    "in this folder", "in the folder", "in my folder", "workspace", "scratch", "pull request", "commit",
    "git ", "npm install", "npm run", "cargo ", "package.json", "node_modules", "unit test",
    "integration test", "compile", "stack trace", "error:", "save to", "save as", "on disk",
    "on the desktop", "the desktop", "desktop", "downloads", "documents folder", "word document", "docx",
    "xlsx", "pptx", "powerpoint", "power point", "pdf file", ".pdf", ".docx", ".xlsx", ".pptx", "playwright",
    "screenshot", "powershell", "terminal", "active browser", "my browser", "localhost", "dev server", "excel",
];

fn artifact_words(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .collect()
}

/// True when a plain chat message is asking for a visual/deliverable artifact
/// that can be built directly in chat (rather than a coding task on disk).
pub fn looks_like_artifact_request(message: &str) -> bool {
    let t = message.trim();
    if t.is_empty() || t.starts_with('/') || t.contains("```") {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if ARTIFACT_EXCLUDES.iter().any(|w| lower.contains(w)) {
        return false;
    }
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    let first = words.first().copied().unwrap_or("");
    // Advice questions ("how do I make a chart in Sheets?") aren't requests.
    if matches!(first, "how" | "why" | "what" | "when" | "where" | "should")
        && !lower.contains("can you")
        && !lower.contains("could you")
        && !lower.contains("would you")
    {
        return false;
    }
    const VERBS: &[&str] = &[
        "make", "create", "build", "design", "generate", "draw", "render", "plot", "visualize", "visualise",
        "prototype", "craft", "mock", "code", "give", "want", "need",
    ];
    if !words.iter().any(|w| VERBS.contains(w)) {
        return false;
    }
    const NOUNS: &[&str] = &[
        "artifact", "visualizer", "visualiser", "visualization", "visualisation", "graph", "chart", "diagram",
        "flowchart", "infographic", "dashboard", "webpage", "website", "site", "page", "html", "svg",
        "interactive", "calculator", "timer", "stopwatch", "pomodoro", "clock", "game", "quiz", "survey", "form",
        "player", "editor", "simulator", "canvas", "animation", "widget", "tracker", "kanban", "planner",
        "calendar", "portfolio", "gallery", "resume", "poster", "invoice", "spreadsheet", "table", "checklist",
        "timeline", "map", "tool", "app", "application", "document", "report", "slides", "presentation",
        "mockup", "wireframe", "prototype", "template", "mindmap", "heatmap", "data",
    ];
    let has_noun = words.iter().any(|w| NOUNS.contains(w))
        || [
            "web page",
            "landing page",
            "one-pager",
            "cheat sheet",
            "cheatsheet",
            "mind map",
            "todo list",
            "to-do list",
            "progress ring",
        ]
        .iter()
        .any(|p| lower.contains(p));
    has_noun
}

/// True when a short follow-up in a chat that already has an artifact looks
/// like an iteration request ("more interactive", "make it dark", "add a
/// search box", "change the colors"). Those should also go straight to
/// `create_artifact` without long reasoning or shell detours. Questions,
/// side-effect asks (email/schedule/save/…) and coding-on-disk requests stay
/// on the normal path.
pub fn looks_like_artifact_followup(message: &str) -> bool {
    let t = message.trim();
    if t.is_empty() || t.starts_with('/') || t.contains("```") {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if ARTIFACT_EXCLUDES.iter().any(|w| lower.contains(w)) {
        return false;
    }
    const NO_EDIT: &[&str] = &[
        "email", "e-mail", "send ", "schedule", "remind", "summarize", "explain", "translate", "delete the",
        "download", "export to", "share", "tweet", "post to", "search the web", "look up", "open in",
    ];
    if NO_EDIT.iter().any(|w| lower.contains(w)) {
        return false;
    }
    let words = artifact_words(&lower);
    if words.is_empty() || words.len() > 60 {
        return false;
    }
    let first = words[0];
    if matches!(first, "how" | "why" | "what" | "when" | "where" | "who" | "which" | "should" | "is" | "are" | "does" | "do")
        && !lower.contains("can you")
        && !lower.contains("could you")
        && !lower.contains("would you")
    {
        return false;
    }
    const EDIT_WORDS: &[&str] = &[
        "more", "less", "add", "remove", "change", "update", "redesign", "restyle", "improve", "polish",
        "fix", "tweak", "adjust", "animate", "animated", "animation", "interactive", "responsive", "mobile",
        "dark", "light", "color", "colors", "colours", "colour", "theme", "style", "styled", "layout",
        "sort", "sorting", "filter", "filtering", "search", "bigger", "smaller", "cleaner", "simpler",
        "prettier", "better", "nicer", "make", "turn", "also", "redo", "regenerate", "again", "try",
        "version", "refresh", "modern", "sleek", "compact", "spacing", "font", "fonts", "round", "gradient",
        "chart", "graph", "button", "buttons", "tab", "tabs", "card", "cards", "title", "label", "labels",
        "grid", "table", "tooltip", "slider", "toggle", "legend", "hover", "click", "drag", "zoom",
    ];
    words.iter().any(|w| EDIT_WORDS.contains(w))
}

/// Whether the artifact tool is offered to this model. Rollout is intentionally
/// limited to OpenCode and Claude model families for now.
pub fn is_supported_model(product_id: &str, provider: &str, real_model_id: &str) -> bool {
    let id = product_id.trim().to_ascii_lowercase();
    let prov = provider.trim().to_ascii_lowercase();
    let real = real_model_id.trim().to_ascii_lowercase();
    if id.starts_with("opencode:") || id.starts_with("opencode-go:") || prov == "opencode" || prov == "opencode-go" {
        return true;
    }
    // Claude through local credentials (Claude Code's key), Anthropic API keys,
    // a custom Anthropic-compatible endpoint, or a router/Claude alias.
    if id == "__claude_code__" || id == "claude_code" || id.contains("claude") || real.contains("claude") {
        return true;
    }
    prov == "anthropic" || prov == "claude_code" || prov.contains("anthropic") || prov.contains("claude")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltArtifact {
    /// Canonical kind in the generated `[[DOCUMENT]]` block.
    pub kind: &'static str,
    /// Friendly label used in the tool result ("document", "web page", ...).
    pub label: &'static str,
    pub title: String,
    pub language: Option<String>,
    pub content: String,
    pub lines: usize,
    /// The full block appended to the assistant message.
    pub block: String,
}

impl BuiltArtifact {
    pub fn tool_reply(&self) -> String {
        format!(
            "Created the {} artifact \"{}\" ({} {}). It is already visible to the user as an artifact card in the chat. Do not repeat its content. Reply with at most two short sentences about what it is or how to try it.",
            self.label,
            self.title,
            self.lines,
            if self.lines == 1 { "line" } else { "lines" },
        )
    }
}

fn arg(params: &Value, key: &str) -> String {
    params.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn clean_title(raw: &str) -> String {
    let mut out = String::new();
    let mut last_space = false;
    for ch in raw.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if ch.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    let cleaned = out
        .trim()
        .replace('"', "'")
        .replace("]]", "] ]")
        .replace("[[", "[ [");
    cleaned.chars().take(80).collect::<String>().trim().to_string()
}

fn clean_language(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '-' | '_' | '.'))
        .take(24)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn normalize_kind(raw: &str, language: &Option<String>, content: &str) -> Result<(&'static str, &'static str, Option<String>), String> {
    let raw = raw.to_ascii_lowercase();
    let lang = language.clone();
    match raw.as_str() {
        "doc" | "document" | "markdown" | "md" => Ok(("doc", "document", None)),
        "sheet" | "spreadsheet" | "table" | "csv" | "tsv" => Ok(("sheet", "spreadsheet", None)),
        "graph" | "chart" => Ok(("graph", "chart", None)),
        "diagram" | "mermaid" | "flow" | "flowchart" => Ok(("diagram", "diagram", Some("mermaid".into()))),
        "code" | "script" => {
            let lang = lang.or_else(|| guess_code_language(content)).or_else(|| Some("text".into()));
            Ok(("code", "code", lang))
        }
        "react" | "jsx" | "tsx" => Ok(("code", "code", Some(if raw == "tsx" { "tsx".into() } else { "jsx".into() }))),
        "preview" | "html" | "web" | "page" | "html_page" | "svg" => {
            let is_svg = raw == "svg"
                || lang.as_deref() == Some("svg")
                || (content.to_ascii_lowercase().contains("<svg") && !content.to_ascii_lowercase().contains("<html"));
            let lang = if is_svg {
                Some("svg".into())
            } else {
                lang.filter(|l| l == "html" || l == "svg").or_else(|| Some("html".into()))
            };
            Ok(("preview", if is_svg { "SVG" } else { "web page" }, lang))
        }
        "" => Err("kind is required: one of doc, sheet, graph, diagram, code, preview.".into()),
        other => Err(format!(
            "Unknown artifact kind \"{}\". Use one of: doc, sheet, graph, diagram, code, preview.",
            other.chars().take(30).collect::<String>()
        )),
    }
}

fn guess_code_language(content: &str) -> Option<String> {
    let t = content.trim_start();
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        Some("html".into())
    } else if lower.starts_with("<svg") {
        Some("svg".into())
    } else if (lower.starts_with('{') || lower.starts_with('[')) && serde_json::from_str::<Value>(t).is_ok() {
        Some("json".into())
    } else if t.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("def ") || l.starts_with("import ") || l.starts_with("from ") && l.contains(" import ")
    }) && t.contains(':') {
        Some("python".into())
    } else if t.lines().any(|l| l.trim_start().starts_with("fn ") || l.trim_start().starts_with("pub fn ") || l.trim_start().starts_with("use ")) {
        Some("rust".into())
    } else if t.contains("export default") || t.contains("function ") || t.contains("=>") || t.contains("console.log(") {
        Some("javascript".into())
    } else if lower.contains("select ") && lower.contains(" from ") {
        Some("sql".into())
    } else {
        None
    }
}

fn default_title(kind: &str) -> &'static str {
    match kind {
        "doc" => "Document",
        "sheet" => "Spreadsheet",
        "graph" => "Chart",
        "diagram" => "Diagram",
        "code" => "Code",
        _ => "Web page",
    }
}

/// Validates tool arguments and builds the canonical artifact block.
pub fn build(params: &Value) -> Result<BuiltArtifact, String> {
    let raw_kind = arg(params, "kind");
    let raw_title = arg(params, "title");
    let raw_content = arg(params, "content");
    let raw_language = clean_language(&arg(params, "language"));

    if raw_content.is_empty() {
        return Err("content is required: put the complete artifact body in the content argument (never a placeholder or summary).".into());
    }
    if raw_content.chars().count() > MAX_CONTENT_CHARS {
        return Err(format!(
            "This artifact is too large ({} characters; the limit is {}). Split it into smaller artifacts or trim it.",
            raw_content.chars().count(),
            MAX_CONTENT_CHARS
        ));
    }
    // Normalize line endings so line counts and generated blocks are stable.
    let content = raw_content.replace("\r\n", "\n").replace('\r', "\n");
    let content = content.trim_matches('\n').trim_end().to_string();
    if content.is_empty() {
        return Err("content is empty after trimming whitespace.".into());
    }
    if content.to_ascii_lowercase().contains("[[/document]]") || content.to_ascii_lowercase().contains("[[/artifact]]") {
        return Err("content cannot contain an artifact closing marker ([[/DOCUMENT]] or [[/ARTIFACT]]). Escape or remove that literal text and call create_artifact again.".into());
    }

    let (kind, label, language) = normalize_kind(&raw_kind, &raw_language, &content)?;
    let title = clean_title(&raw_title);
    let title = if title.is_empty() { default_title(kind).to_string() } else { title };
    let lines = content.lines().count().max(1);
    let lang_attr = match (&language, kind) {
        (Some(lang), "preview" | "code") => format!(" language=\"{lang}\""),
        _ => String::new(),
    };
    let block = format!("[[DOCUMENT kind=\"{kind}\" title=\"{title}\"{lang_attr}]]\n{content}\n[[/DOCUMENT]]");
    Ok(BuiltArtifact {
        kind,
        label,
        title,
        language,
        content,
        lines,
        block,
    })
}

/// Keeps only canonical artifact blocks from an assistant text buffer. Called
/// when a later tool call would normally clear earlier narration: artifacts
/// already shown must survive in the persisted message.
pub fn preserve_blocks(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out: Vec<&str> = Vec::new();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let Some(rel) = lower[cursor..].find("[[") else { break };
        let start = cursor + rel;
        let tail = &lower[start..];
        let (keyword, prefix_len) = if tail.starts_with("[[document") {
            ("document", "[[document".len())
        } else if tail.starts_with("[[artifact") {
            ("artifact", "[[artifact".len())
        } else {
            cursor = start + 2;
            continue;
        };
        match tail.as_bytes().get(prefix_len) {
            Some(b' ') | Some(b'\t') | Some(b']') => {}
            _ => {
                cursor = start + 2;
                continue;
            }
        }
        let Some(open_end_rel) = text[start..].find("]]") else { break };
        let body_start = start + open_end_rel + 2;
        let close_tag = format!("[[/{keyword}]]");
        let Some(close_rel) = lower[body_start..].find(&close_tag) else {
            // Unclosed block: leave nothing half-written behind.
            break;
        };
        let end = body_start + close_rel + close_tag.len();
        out.push(&text[start..end]);
        cursor = end;
    }
    if out.is_empty() {
        String::new()
    } else {
        let mut joined = out.join("\n\n");
        joined.push_str("\n\n");
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_request_detection() {
        // Direct visual build requests.
        assert!(looks_like_artifact_request("make a visualizer of a graph"));
        assert!(looks_like_artifact_request("Make an interactive HTML artifact: a pomodoro timer with start, pause, reset, and a progress ring."));
        assert!(looks_like_artifact_request("can you create a dashboard for my weekly metrics?"));
        assert!(looks_like_artifact_request("build me a landing page for a coffee shop"));
        assert!(looks_like_artifact_request("draw an org chart"));
        assert!(looks_like_artifact_request("visualize this data"));
        // Advice, normal coding, and disk-file tasks stay on the normal path.
        assert!(!looks_like_artifact_request("how do I make a chart in Excel?"));
        assert!(!looks_like_artifact_request("what is a graph?"));
        assert!(!looks_like_artifact_request("fix the bug in this repo and run cargo test"));
        assert!(!looks_like_artifact_request("make a PDF file on the desktop"));
        assert!(!looks_like_artifact_request("write a function to parse CSV"));
        assert!(!looks_like_artifact_request("/sort-my-chats"));
        assert!(!looks_like_artifact_request("make a page that pulls data from my localhost dev server"));
        assert!(!looks_like_artifact_request("make a visualizer with this code\n```js\nconsole.log(1)\n```"));
    }

    #[test]
    fn artifact_followup_detection() {
        assert!(looks_like_artifact_followup("more interactive"));
        assert!(looks_like_artifact_followup("make it dark mode"));
        assert!(looks_like_artifact_followup("add a search box and make the bars animate"));
        assert!(looks_like_artifact_followup("can you make the colors blue?"));
        assert!(looks_like_artifact_followup("smaller title, cleaner layout"));
        // Questions, other tasks and disk work stay normal.
        assert!(!looks_like_artifact_followup("what does this chart show?"));
        assert!(!looks_like_artifact_followup("explain the code"));
        assert!(!looks_like_artifact_followup("email this to Sam"));
        assert!(!looks_like_artifact_followup("save this to the desktop"));
        assert!(!looks_like_artifact_followup("that looks good thanks"));
        assert!(!looks_like_artifact_followup("fix the bug in the repo"));
    }

    #[test]
    fn only_opencode_and_claude_models_get_the_tool() {
        assert!(is_supported_model("opencode-go:deepseek-v4.1-flash", "opencode-go", "deepseek-v4.1-flash"));
        assert!(is_supported_model("opencode:claude-sonnet-4-5", "opencode", "claude-sonnet-4-5"));
        assert!(is_supported_model("__claude_code__", "anthropic", "claude-sonnet-4-5"));
        assert!(is_supported_model("my-custom", "anthropic", "claude-sonnet-4-5"));
        assert!(is_supported_model("zwork-auto", "zwork_router", "anthropic/claude-sonnet-4.5"));
        assert!(!is_supported_model("zwork-auto", "zwork_router", "openai/gpt-4.1"));
        assert!(!is_supported_model("gpt-4o", "openai", "gpt-4o"));
        assert!(!is_supported_model("gemini-2.5-pro", "google", "gemini-2.5-pro"));
    }

    #[test]
    fn doc_builds_canonical_block() {
        let built = build(&json!({
            "kind": "doc",
            "title": "Launch \"Plan\"",
            "content": "# Launch Plan\n\n- Ship it\n"
        }))
        .unwrap();
        assert_eq!(built.kind, "doc");
        assert_eq!(built.label, "document");
        assert_eq!(built.title, "Launch 'Plan'");
        assert_eq!(built.lines, 3);
        assert_eq!(
            built.block,
            "[[DOCUMENT kind=\"doc\" title=\"Launch 'Plan'\"]]\n# Launch Plan\n\n- Ship it\n[[/DOCUMENT]]"
        );
        assert!(built.tool_reply().contains("already visible"));
    }

    #[test]
    fn preview_svg_sets_language_attr() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"4\"/></svg>";
        let built = build(&json!({ "kind": "preview", "title": "Badge", "content": svg })).unwrap();
        assert_eq!(built.kind, "preview");
        assert_eq!(built.label, "SVG");
        assert_eq!(built.language.as_deref(), Some("svg"));
        assert!(built.block.starts_with("[[DOCUMENT kind=\"preview\" title=\"Badge\" language=\"svg\"]]\n"));
        let html = build(&json!({ "kind": "preview", "title": "Page", "content": "<section><h1>Hi</h1><p>Hello</p></section>" })).unwrap();
        assert_eq!(html.label, "web page");
        assert_eq!(html.language.as_deref(), Some("html"));
    }

    #[test]
    fn aliases_and_language_inference_work() {
        let chart = build(&json!({ "kind": "chart", "title": "Spend", "content": "{\"type\":\"bar\",\"x\":\"team\",\"series\":[\"usd\"],\"data\":[{\"team\":\"Ops\",\"usd\":10}]}" })).unwrap();
        assert_eq!(chart.kind, "graph");
        let mermaid = build(&json!({ "kind": "diagram", "title": "Flow", "content": "graph TD\n  A --> B" })).unwrap();
        assert_eq!(mermaid.kind, "diagram");
        let code = build(&json!({ "kind": "code", "title": "Booking", "content": "def run():\n    return 1\n" })).unwrap();
        assert_eq!(code.kind, "code");
        assert_eq!(code.language.as_deref(), Some("python"));
        assert!(code.block.contains(" language=\"python\"]]"));
        let tsx = build(&json!({ "kind": "tsx", "title": "Card", "content": "export default function Card() { return <div />; }" })).unwrap();
        assert_eq!(tsx.language.as_deref(), Some("tsx"));
    }

    #[test]
    fn bad_kind_empty_content_and_closing_marker_are_rejected_for_the_model() {
        assert!(build(&json!({ "kind": "slides", "title": "x", "content": "hi" })).unwrap_err().contains("Unknown artifact kind"));
        assert!(build(&json!({ "kind": "doc", "title": "x", "content": "   " })).unwrap_err().contains("content is required"));
        let err = build(&json!({ "kind": "doc", "title": "x", "content": "oops [[/DOCUMENT]] here" })).unwrap_err();
        assert!(err.contains("closing marker"));
    }

    #[test]
    fn preserve_blocks_keeps_artifacts_and_drops_narration() {
        let text = "I'll make that now.\n\n[[DOCUMENT kind=\"doc\" title=\"One\"]]\nA\n[[/DOCUMENT]]\n\nNow checking another tool.\n\n[[DOCUMENT kind=\"graph\" title=\"Two\"]]\n{}\n[[/DOCUMENT]]\n\nmore narration";
        let kept = preserve_blocks(text);
        assert!(kept.starts_with("[[DOCUMENT kind=\"doc\" title=\"One\"]]\nA\n[[/DOCUMENT]]"));
        assert!(kept.contains("[[DOCUMENT kind=\"graph\" title=\"Two\"]]\n{}\n[[/DOCUMENT]]"));
        assert!(!kept.contains("narration"));
        assert_eq!(preserve_blocks("just text"), "");
        assert_eq!(preserve_blocks("[[DOCUMENT kind=\"doc\" title=\"Broken\"]]\nno close"), "");
    }
}
