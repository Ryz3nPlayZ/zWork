//! `web_fetch`: read a URL the way opencode's `webfetch` does — HTML becomes
//! markdown (or plain text), images come back as images, and documents
//! (PDF, Word, Excel, PowerPoint) go through the same extractor as local
//! files. Output past the usual budget is saved to a private file the model can
//! page through with `read`, instead of being thrown away.

use crate::http_body::CappedBody;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Node, NodeData, RcDom};
use serde_json::{json, Value};

use crate::harness::agent_types::{AgentTool, AgentToolResult, AgentToolUpdateCallback, ReplayPolicy, ToolFuture};
use crate::harness::types::{AbortSignal, ImageContent, UserContent};

use super::truncate::{format_size, truncate_or_spill};

pub const WEB_FETCH_SNIPPET: &str = "Fetch a URL and read it as markdown, text, or HTML";
const MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const MAX_TIMEOUT_SECS: u64 = 120;
const BROWSER_UA: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// Page chrome that is never the content the model asked for.
const SKIP_TAGS: &[&str] = &["script", "style", "noscript", "template", "svg", "canvas", "iframe", "nav", "footer", "head", "button"];

#[derive(Default)]
pub struct WebFetchTool;

#[derive(serde::Deserialize)]
struct Args {
    url: String,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    timeout: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Markdown,
    Text,
    Html,
}

impl AgentTool for WebFetchTool {
    fn name(&self) -> &str {
        "web_fetch"
    }
    fn label(&self) -> &str {
        "Fetch"
    }
    fn description(&self) -> &str {
        "Fetch a URL and return its content. Web pages are converted to markdown by default (format: \"text\" strips \
         formatting, \"html\" returns the raw page). PDFs and Office documents are extracted to text; images are returned \
         as images. Use it to read a page the user links, documentation, or a search result. Only http(s) URLs; \
         responses over 5MB are rejected. Long output is saved to a file you can `read` with offset/limit."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url": { "type": "string", "description": "The URL to fetch (http:// or https://)" },
                "format": { "type": "string", "enum": ["markdown", "text", "html"], "description": "How to return a web page (default: markdown)" },
                "timeout": { "type": "number", "description": format!("Timeout in seconds (default {DEFAULT_TIMEOUT_SECS}, max {MAX_TIMEOUT_SECS})") }
            },
            "required": ["url"]
        })
    }
    fn prompt_snippet(&self) -> Option<&str> {
        Some(WEB_FETCH_SNIPPET)
    }
    fn replay(&self) -> ReplayPolicy {
        ReplayPolicy::Safe
    }
    fn execute<'a>(&'a self, _id: &'a str, params: Value, signal: Option<&'a AbortSignal>, _on_update: AgentToolUpdateCallback) -> ToolFuture<'a> {
        Box::pin(async move {
            let args: Args = serde_json::from_value(params).map_err(|e| format!("Invalid web_fetch arguments: {e}"))?;
            let format = match args.format.as_deref() {
                Some("text") => Format::Text,
                Some("html") => Format::Html,
                _ => Format::Markdown,
            };
            let url = normalize_url(&args.url)?;
            let timeout = Duration::from_secs(args.timeout.map(|t| t.max(1.0) as u64).unwrap_or(DEFAULT_TIMEOUT_SECS).min(MAX_TIMEOUT_SECS));
            let aborted = async {
                match signal {
                    Some(s) => s.cancelled().await,
                    None => std::future::pending().await,
                }
            };
            let fetched = tokio::select! {
                r = tokio::time::timeout(timeout, fetch(&url, format)) => r.map_err(|_| format!("Timed out after {}s fetching {url}", timeout.as_secs())).and_then(|r| r),
                _ = aborted => return Err("Fetch aborted".into()),
            };
            match fetched {
                Ok(f) => render(&url, format, f).await,
                // Blocked or unreachable for a plain request (bot walls, 403s): let Jina's reader try.
                Err(e) => match jina_reader(&url).await {
                    Some(text) => Ok(AgentToolResult::text(truncate_or_spill(&format!("{url} (read via r.jina.ai)"), &text, "md"))),
                    None => Err(e),
                },
            }
        })
    }
}

struct Fetched {
    final_url: String,
    mime: String,
    bytes: Vec<u8>,
}

fn normalize_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let url = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else if !raw.contains("://") && raw.contains('.') {
        format!("https://{raw}")
    } else {
        return Err(format!("URL must start with http:// or https:// (got {raw})"));
    };
    reqwest::Url::parse(&url).map_err(|e| format!("Invalid URL {url}: {e}"))?;
    Ok(url)
}

fn client(ua: &str) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(ua)
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| e.to_string())
}

async fn fetch(url: &str, format: Format) -> Result<Fetched, String> {
    let accept = match format {
        Format::Markdown => "text/markdown;q=1.0, text/x-markdown;q=0.9, text/plain;q=0.8, text/html;q=0.7, */*;q=0.1",
        Format::Text => "text/plain;q=1.0, text/markdown;q=0.9, text/html;q=0.8, */*;q=0.1",
        Format::Html => "text/html;q=1.0, application/xhtml+xml;q=0.9, */*;q=0.1",
    };
    let get = |ua: &str| {
        let c = client(ua);
        async move { c?.get(url).header("Accept", accept).header("Accept-Language", "en-US,en;q=0.9").send().await.map_err(|e| describe(&e)) }
    };
    let mut resp = get(BROWSER_UA).await?;
    // Cloudflare challenges browser-looking agents that can't run JS; an
    // honest agent string is often let through.
    if resp.status() == 403 && resp.headers().get("cf-mitigated").is_some_and(|v| v == "challenge") {
        resp = get(concat!("zWork/", env!("CARGO_PKG_VERSION"))).await?;
    }
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{url} returned HTTP {}", status));
    }
    if resp.content_length().is_some_and(|n| n as usize > MAX_RESPONSE_BYTES) {
        return Err(format!("Response too large (over {})", format_size(MAX_RESPONSE_BYTES)));
    }
    let final_url = resp.url().to_string();
    let mime = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().to_lowercase())
        .unwrap_or_default();
    let mut bytes = Vec::new();
    let mut stream = resp;
    while let Some(chunk) = stream.chunk().await.map_err(|e| describe(&e))? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(format!("Response too large (over {})", format_size(MAX_RESPONSE_BYTES)));
        }
    }
    Ok(Fetched { final_url, mime, bytes })
}

/// Jina Reader: free, no key, renders JavaScript and returns markdown.
/// shortcut: keyless limit is ~20 requests/minute per IP; add a JINA_API_KEY header if users hit it.
async fn jina_reader(url: &str) -> Option<String> {
    let resp = client(BROWSER_UA).ok()?
        .get(format!("https://r.jina.ai/{url}"))
        .header("X-Return-Format", "markdown")
        .timeout(Duration::from_secs(25))
        .send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text_capped(MAX_RESPONSE_BYTES).await.ok()?;
    (text.trim().len() >= 200 && !text.contains("requiring CAPTCHA")).then_some(text)
}

fn describe(e: &reqwest::Error) -> String {
    if e.is_connect() {
        format!("Could not connect: {e}")
    } else if e.is_redirect() {
        "Too many redirects".into()
    } else {
        e.to_string()
    }
}

async fn render(url: &str, format: Format, f: Fetched) -> Result<AgentToolResult, String> {
    let details = json!({ "url": url, "finalUrl": f.final_url, "contentType": f.mime, "bytes": f.bytes.len() });
    let source = if f.final_url == url { url.to_string() } else { format!("{url} (redirected to {})", f.final_url) };

    if f.mime.starts_with("image/") && f.mime != "image/svg+xml" {
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD.encode(&f.bytes);
        return Ok(AgentToolResult {
            content: vec![
                UserContent::text(format!("Image from {source} ({}, {})", f.mime, format_size(f.bytes.len()))),
                UserContent::Image(ImageContent { data, mime_type: f.mime.clone() }),
            ],
            details,
            usage: None,
            terminate: None,
        });
    }

    if let Some(ext) = document_extension(&f.mime, &f.final_url) {
        let text = extract_document(&f.bytes, ext).await?;
        return Ok(AgentToolResult::text(truncate_or_spill(&source, &text, "txt")).with_details(details));
    }

    let body = String::from_utf8_lossy(&f.bytes);
    let is_html = f.mime.contains("html") || (f.mime.is_empty() && body.trim_start().starts_with('<'));
    let (text, ext) = match (is_html, format) {
        (true, Format::Markdown) => (absolutize_links(&html_to_markdown(main_content(&body)), &f.final_url), "md"),
        (true, Format::Text) => (markdown_to_text(&html_to_markdown(main_content(&body))), "txt"),
        (true, Format::Html) => (body.into_owned(), "html"),
        (false, _) => (body.into_owned(), "txt"),
    };
    // Pages built by JavaScript come back nearly empty; Jina's free reader renders them.
    if is_html && !matches!(format, Format::Html) && text.trim().len() < 200 {
        if let Some(read) = jina_reader(&f.final_url).await {
            return Ok(AgentToolResult::text(truncate_or_spill(&format!("{source} (read via r.jina.ai)"), &read, "md")).with_details(details));
        }
    }
    if text.trim().is_empty() {
        return Ok(AgentToolResult::text(format!("{source} returned no readable text ({}). It may need JavaScript — try the browser tools.", f.mime)).with_details(details));
    }
    let title = if is_html { page_title(&String::from_utf8_lossy(&f.bytes)) } else { None };
    let header = match title {
        Some(t) => format!("{t}\n{source}"),
        None => source,
    };
    Ok(AgentToolResult::text(truncate_or_spill(&header, &text, ext)).with_details(details))
}

fn document_extension(mime: &str, url: &str) -> Option<&'static str> {
    let by_mime = match mime {
        "application/pdf" => Some("pdf"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        _ => None,
    };
    by_mime.or_else(|| {
        if !(mime.is_empty() || mime == "application/octet-stream") {
            return None;
        }
        let path = url.split(['?', '#']).next().unwrap_or("").to_lowercase();
        ["pdf", "docx", "xlsx", "pptx"].into_iter().find(|e| path.ends_with(&format!(".{e}")))
    })
}

async fn extract_document(bytes: &[u8], ext: &str) -> Result<String, String> {
    let path = std::env::temp_dir().join(format!("zwork-fetch-{}.{ext}", uuid::Uuid::new_v4()));
    tokio::fs::write(&path, bytes).await.map_err(|e| format!("Could not save download: {e}"))?;
    let result = crate::tools::doc_extract::execute_extract_document(&json!({ "path": path.to_string_lossy() })).await;
    let _ = tokio::fs::remove_file(&path).await;
    result
}

/// HTML → CommonMark, dropping scripts, styles and site chrome.
pub fn html_to_markdown(html: &str) -> String {
    collapse_blank_lines(&convert_html(html, SKIP_TAGS))
}

/// HTML from outside, as Markdown. The converter is recursive, so very deeply
/// nested pages and emails get their plain text instead.
pub fn convert_html(html: &str, skip: &[&str]) -> String {
    match parse_shallow(html) {
        Some(tree) => htmd::HtmlToMarkdown::builder().skip_tags(skip.to_vec()).build().tree_to_markdown(&tree),
        None => strip_tags(html),
    }
}

/// Far past any real page, and well within what the converter can take.
const MAX_TREE_DEPTH: usize = 256;

/// The parsed page, or None when it nests past the limit. Parses in pieces, as
/// the parser itself slows down with every element left open.
fn parse_shallow(html: &str) -> Option<Rc<Node>> {
    let mut parser = html5ever::parse_document(RcDom::default(), Default::default());
    let mut rest = html;
    while !rest.is_empty() {
        let (piece, tail) = rest.split_at(rest.floor_char_boundary(16 * 1024));
        parser.process(piece.into());
        let open = OpenElements::default();
        parser.tokenizer.sink.trace_handles(&open);
        if open.0.get() > 4 * MAX_TREE_DEPTH {
            return None;
        }
        rest = tail;
    }
    let tree = parser.finish().document;
    (!too_deep(&tree)).then_some(tree)
}

/// Counts what the parser still holds open.
#[derive(Default)]
struct OpenElements(Cell<usize>);

impl html5ever::tree_builder::Tracer for OpenElements {
    type Handle = Rc<Node>;
    fn trace_handle(&self, _: &Rc<Node>) {
        self.0.set(self.0.get() + 1);
    }
}

fn too_deep(tree: &Rc<Node>) -> bool {
    let mut open = vec![(tree.clone(), 0)];
    while let Some((node, depth)) = open.pop() {
        if depth > MAX_TREE_DEPTH {
            return true;
        }
        open.extend(node.children.borrow().iter().map(|child| (child.clone(), depth + 1)));
        if let NodeData::Element { template_contents, .. } = &node.data {
            open.extend(template_contents.borrow().iter().map(|inner| (inner.clone(), depth + 1)));
        }
    }
    false
}

/// The text between the tags, without comments, scripts and styles. One left
/// open runs to the end of the page, as it does in a browser.
fn strip_tags(html: &str) -> String {
    static TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let tag = TAG.get_or_init(|| {
        regex::Regex::new(
            r"(?is)<script[\s/>].*?(?:</script(?:>|[\s/][^<>]*>?)|\z)|<style[\s/>].*?(?:</style(?:>|[\s/][^<>]*>?)|\z)|<!--.*?(?:-->|\z)|</?[a-z!?][^<>]*>?",
        )
        .expect("valid tag pattern")
    });
    tag.replace_all(html, " ").into_owned()
}

/// The page's own content region when it marks one — a single `<main>`, else
/// a single `<article>` — so headers, sidebars and menus don't bury it.
fn main_content(html: &str) -> &str {
    let lower = html.to_ascii_lowercase();
    for tag in ["main", "article"] {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        let starts: Vec<usize> = lower
            .match_indices(&open)
            .map(|(i, _)| i)
            .filter(|&i| lower[i + open.len()..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace()))
            .collect();
        if let ([start], Some(end)) = (starts.as_slice(), lower.rfind(&close)) {
            if end > *start {
                return &html[*start..end + close.len()];
            }
        }
    }
    html
}

/// Rewrite relative link and image targets against the page URL so the model
/// can follow them with another `web_fetch`.
fn absolutize_links(md: &str, base: &str) -> String {
    use std::sync::OnceLock;
    static LINK: OnceLock<regex::Regex> = OnceLock::new();
    let Ok(base) = reqwest::Url::parse(base) else { return md.to_string() };
    // Targets may carry markdown escapes (`\(`, `\)`), which a URL parser
    // would read as path separators.
    let re = LINK.get_or_init(|| regex::Regex::new(r"\]\(((?:\\.|[^)\s\\])+)").unwrap());
    re.replace_all(md, |c: &regex::Captures| {
        let target = c[1].replace("\\(", "(").replace("\\)", ")");
        let relative = !target.contains("://") && !target.starts_with('#') && !target.starts_with("mailto:") && !target.starts_with("data:");
        match base.join(&target) {
            Ok(u) if relative => format!("]({}", u.as_str().replace('(', "\\(").replace(')', "\\)")),
            _ => c[0].to_string(),
        }
    })
    .into_owned()
}

/// Markdown → plain reading text: link targets, images and emphasis markers go.
fn markdown_to_text(md: &str) -> String {
    use std::sync::OnceLock;
    static RES: OnceLock<[(regex::Regex, &'static str); 4]> = OnceLock::new();
    let res = RES.get_or_init(|| {
        [
            (regex::Regex::new(r"!\[([^\]]*)\]\([^)]*\)").unwrap(), "$1"),
            (regex::Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap(), "$1"),
            (regex::Regex::new(r"(?m)^#{1,6}\s+").unwrap(), ""),
            (regex::Regex::new(r"\*\*|__|`").unwrap(), ""),
        ]
    });
    let mut out = md.to_string();
    for (re, rep) in res {
        out = re.replace_all(&out, *rep).into_owned();
    }
    collapse_blank_lines(&out)
}

fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0;
    for line in s.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.trim().to_string()
}

fn page_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = start + lower[start..].find('>')? + 1;
    let end = open_end + lower[open_end..].find("</title>")?;
    let title = convert_html(&html[open_end..end], &["script"]).trim().to_string();
    (!title.is_empty()).then_some(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on a thread with half the stack a backend worker has.
    #[test]
    fn a_page_nested_very_deep_is_read_as_text() {
        std::thread::Builder::new().stack_size(1 << 20).spawn(|| {
            let cases = [
                ("", "<div>"), ("", "<b>"), ("", "<blockquote>"), ("", "<table>"), ("", "<ul><li>"), ("", "<table><tr><td>"),
                ("", "<div></foo>"), ("", "<path>"), ("<svg>", "<td>"), ("<svg>", "<tr>"), ("<svg>", "<option>"),
                ("<svg>", "<link>"), ("<table>", "<b>"), ("<template>", "<div>"), ("", "<template>"),
            ];
            for (i, (start, tag)) in cases.into_iter().enumerate() {
                if std::env::var("CASE").is_ok_and(|c| c != i.to_string()) { continue; }
                // Past the limit, and a multi-megabyte page.
                for times in [MAX_TREE_DEPTH, 3_000_000 / tag.len()] {
                    let began = std::time::Instant::now();
                    // As emails do: svg is read too.
                    let md = convert_html(&format!("{start}{}hello", tag.repeat(times)), &["script"]);
                    assert!(md.contains("hello"), "{start}{tag}");
                    assert!(began.elapsed().as_secs() < 60, "{start}{tag} x{times} took {:?}", began.elapsed());
                }
                // Just under it, the converter copes.
                convert_html(&format!("{start}{}hello", tag.repeat((MAX_TREE_DEPTH - 10) / tag.matches('<').count())), &["script"]);
            }
        }).unwrap().join().unwrap();
        // A long page of unclosed paragraphs isn't deep.
        assert!(html_to_markdown(&format!("<h1>Title</h1>{}", "<p>one<br><li>two".repeat(20_000))).starts_with("# Title\n"));
    }

    #[test]
    fn plain_text_leaves_out_scripts_and_styles() {
        let page = "<STYLE>a{}</STYLE><script src=x>if (a<b) c()</script >one<!-- two > --><b\nid=x>1 < 2</b><style/>p{}";
        assert_eq!(strip_tags(page).split_whitespace().collect::<Vec<_>>(), ["one", "1", "<", "2"]);
        // Nothing here ever closes, so each start could mean a scan to the end.
        for open in ["<", "<a ", "<script", "<script ", "<!--", "</script", "<style><!--"] {
            let began = std::time::Instant::now();
            strip_tags(&open.repeat(3_000_000 / open.len()));
            assert!(began.elapsed().as_secs() < 60, "{open} took {:?}", began.elapsed());
        }
    }

    #[test]
    fn converts_html_and_drops_chrome() {
        let html = r#"<html><head><title>Docs &amp; more</title><style>x{}</style></head><body>
            <nav><a href="/">Home</a></nav>
            <h1>Hello</h1><p>Some <strong>bold</strong> <a href="https://x.dev">link</a>.</p>
            <script>alert(1)</script><footer>© 2026</footer></body></html>"#;
        let md = html_to_markdown(html);
        assert!(md.contains("# Hello") && md.contains("**bold**") && md.contains("[link](https://x.dev)"), "{md}");
        assert!(!md.contains("alert") && !md.contains("Home") && !md.contains("2026"), "{md}");
        assert_eq!(markdown_to_text(&md), "Hello\n\nSome bold link.");
        assert_eq!(page_title(html).as_deref(), Some("Docs & more"));
    }

    #[test]
    fn prefers_main_and_resolves_links() {
        let html = r##"<header>Menu</header><main id="c"><p><a href="/wiki/X_(y)">X</a> <a href="#top">top</a> <a href="https://y.dev/">Y</a></p></main><aside>ads</aside>"##;
        let md = absolutize_links(&html_to_markdown(main_content(html)), "https://en.wikipedia.org/wiki/Rust");
        assert_eq!(md, "[X](https://en.wikipedia.org/wiki/X_\\(y\\)) [top](#top) [Y](https://y.dev/)");
        assert_eq!(main_content("<mainframe>x</mainframe>"), "<mainframe>x</mainframe>");
    }

    #[test]
    fn urls_and_documents() {
        assert_eq!(normalize_url("example.com/a").unwrap(), "https://example.com/a");
        assert!(normalize_url("file:///etc/passwd").is_err());
        assert_eq!(document_extension("application/pdf", "https://x/y"), Some("pdf"));
        assert_eq!(document_extension("application/octet-stream", "https://x/report.DOCX?dl=1"), Some("docx"));
        assert_eq!(document_extension("text/html", "https://x/a.pdf"), None);
    }

    /// `cargo test live_fetch -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_fetch() {
        let noop: AgentToolUpdateCallback = std::sync::Arc::new(|_| {});
        for (url, fmt) in [
            ("example.com", "markdown"),
            ("https://en.wikipedia.org/wiki/Rust_(programming_language)", "markdown"),
            ("https://www.w3.org/WAI/ER/tests/xhtml/testfiles/resources/pdf/dummy.pdf", "markdown"),
        ] {
            let r = WebFetchTool.execute("1", json!({ "url": url, "format": fmt }), None, noop.clone()).await;
            let text = r.map(|r| r.text_content()).unwrap_or_else(|e| format!("ERR {e}"));
            println!("=== {url}\n{}\n...\n{}\n", &text[..text.len().min(400)], &text[text.len().saturating_sub(300)..]);
        }
    }
}
