//! Files the agent made: which paths a reply names, whether they exist, and
//! opening, showing and previewing them. Mirrors `FileChip.tsx` and the
//! `/api/files/*` calls in `app/src/lib/api.ts`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::app::{api_error_text, Root};
use crate::model::{UiMessage, UiTool};
use crate::runtime::runtime;
use crate::theme::Palette;
use crate::ui::widgets;

/// Same rule as `looksLikeFile` in FileChip.tsx: an optional `~/`, `/`, `./`
/// or `../`, folders, then a name with a short letter-first extension. Spaces
/// are fine ("Q3 Budget.xlsx"); a false match only costs one existence check.
pub fn looks_like_file(s: &str) -> bool {
    if s.len() >= 260 || s.starts_with("//") || s.starts_with("\\\\") {
        return false;
    }
    if s.chars().any(|c| matches!(c, '\t' | '\n' | '\r' | '`' | '*' | '?' | '<' | '>' | '|' | '"')) {
        return false;
    }
    let rest = ["~/", "../", "./", "/"].iter().find_map(|p| s.strip_prefix(p)).unwrap_or(s);
    if rest.split('/').any(str::is_empty) {
        return false;
    }
    let name = rest.rsplit('/').next().unwrap_or(rest);
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    !stem.is_empty()
        && (1..=5).contains(&ext.len())
        && ext.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
}

/// A markdown link's target as a path on this computer, or None for web links
/// (`localPath` in Message.tsx): `file://` and `%`-escapes removed.
fn local_link_path(href: &str) -> Option<String> {
    let lower = href.to_ascii_lowercase();
    if href.starts_with('#') || ["http:", "https:", "mailto:", "tel:", "irc:", "ircs:", "xmpp:"].iter().any(|p| lower.starts_with(p)) {
        return None;
    }
    let mut p = href.to_string();
    if lower.starts_with("file:") {
        p = p[5..].to_string();
        if let Some(r) = p.strip_prefix("//localhost") {
            p = r.to_string();
        } else if let Some(r) = p.strip_prefix("//") {
            p = r.to_string();
        }
    }
    let p = percent_decode(&p);
    // file:///C:/x becomes /C:/x; make it C:/x.
    let b = p.as_bytes();
    if b.len() > 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' && (b[3] == b'/' || b[3] == b'\\') {
        return Some(p[1..].to_string());
    }
    Some(p)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            // Bytes, not a str slice: the two after '%' may sit inside a multi-byte character.
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Paths a reply names: inline `code` spans and links that look like files, in
/// order, once each. Fenced code blocks are skipped.
pub fn reply_file_paths(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut add = |s: String| {
        let s = s.trim().to_string();
        if looks_like_file(&s) && !found.contains(&s) {
            found.push(s);
        }
    };
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let parts: Vec<&str> = line.split('`').collect();
        // Odd pieces sit between a pair of backticks; an unclosed last one doesn't count.
        for (i, piece) in parts.iter().enumerate() {
            if i % 2 == 1 && i + 1 < parts.len() {
                add(piece.to_string());
            }
        }
        // [label](target): not images, not targets with spaces or nested brackets.
        let mut rest = line;
        while let Some(at) = rest.find("](") {
            let before = &rest[..at];
            let after = &rest[at + 2..];
            let Some(end) = after.find(')') else { break };
            let is_image = before.rfind('[').is_some_and(|o| before[..o].ends_with('!'));
            if !is_image {
                if let Some(p) = local_link_path(after[..end].trim()) {
                    add(p);
                }
            }
            rest = &after[end..];
        }
    }
    found
}

/// The picture a finished `generate_image` call made: its result is `{"path": ...}`.
pub fn generated_image_path(tool: &UiTool) -> Option<String> {
    if tool.name != "generate_image" || !tool.done || !tool.ok {
        return None;
    }
    let v: Value = serde_json::from_str(tool.result.as_deref()?).ok()?;
    v.get("path")?.as_str().filter(|p| !p.is_empty()).map(str::to_string)
}

/// Pictures the chat can show itself.
pub fn is_shown_image(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp")
}

/// A web page (`previewKind` "html" in FilePreview.tsx).
fn is_web_page(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

fn icon_for(name: &str) -> IconName {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "xlsx" | "xls" | "csv" | "tsv" | "numbers" | "ods" => IconName::FileSpreadsheet,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "heic" => IconName::FileImage,
        "docx" | "doc" | "pdf" | "md" | "txt" | "rtf" | "pages" | "odt" | "html" => IconName::FileText,
        _ => IconName::File,
    }
}

#[derive(Clone)]
pub enum Pic {
    Loading,
    Ready(PathBuf),
    Failed,
}

#[derive(Default)]
struct Inner {
    /// path -> exists, as the backend said. Absent until answered.
    exists: HashMap<String, bool>,
    asked: HashSet<String>,
    pics: HashMap<String, Pic>,
}

/// What the chat knows about the files replies name. Read while drawing
/// (`&Root`), filled by background answers.
#[derive(Clone, Default)]
pub struct FilesState(Rc<RefCell<Inner>>);

impl FilesState {
    fn exists(&self, p: &str) -> bool {
        self.0.borrow().exists.get(p).copied().unwrap_or(false)
    }
    /// A made picture by its path, or a page's own picture by the page's address.
    pub(crate) fn pic(&self, p: &str) -> Option<Pic> {
        self.0.borrow().pics.get(p).cloned()
    }
}

impl Root {
    /// Asks the backend which of these paths exist (once each), then fetches
    /// the pictures among the ones that do, plus `pictures` unconditionally.
    pub(crate) fn ensure_files(&self, paths: &[String], pictures: &[String], cx: &mut Context<Self>) {
        let new: Vec<String> = {
            let mut s = self.files.0.borrow_mut();
            paths.iter().filter(|p| s.asked.insert((*p).clone())).cloned().collect()
        };
        if !new.is_empty() {
            let api = self.api.clone();
            let (tx, rx) = async_channel::bounded(1);
            runtime().spawn(async move {
                let r = api.post("/api/files/stat", json!({ "paths": new })).await;
                let _ = tx.send((new, r)).await;
            });
            cx.spawn(async move |this, cx| {
                let Ok((asked, r)) = rx.recv().await else { return };
                let existing: Vec<String> = r
                    .ok()
                    .and_then(|v| v.get("existing").cloned())
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let _ = this.update(cx, |root, cx| {
                    let mut pics = Vec::new();
                    {
                        let mut s = root.files.0.borrow_mut();
                        for p in &asked {
                            let yes = existing.contains(p);
                            s.exists.insert(p.clone(), yes);
                            if yes && is_shown_image(p) {
                                pics.push(p.clone());
                            }
                        }
                    }
                    root.fetch_pictures(&pics, cx);
                    cx.notify();
                });
            })
            .detach();
        }
        self.fetch_pictures(pictures, cx);
    }

    pub(crate) fn fetch_pictures(&self, paths: &[String], cx: &mut Context<Self>) {
        for p in paths {
            {
                let mut s = self.files.0.borrow_mut();
                if s.pics.contains_key(p) {
                    continue;
                }
                s.pics.insert(p.clone(), Pic::Loading);
            }
            let api = self.api.clone();
            let path = p.clone();
            let (tx, rx) = async_channel::bounded(1);
            runtime().spawn(async move {
                // Same requests as `api.outputFile` and `api.pagePicture`.
                let page = path.starts_with("http://") || path.starts_with("https://");
                let got = if page {
                    api.get_bytes(&format!("/api/page-picture?url={}", crate::api::urlencode(&path))).await
                } else {
                    api.post_bytes("/api/files/output-image", json!({ "path": path })).await
                };
                let out = match got {
                    Ok(bytes) => {
                        let ext = if page { "page".into() } else { path.rsplit('.').next().unwrap_or("png").to_ascii_lowercase() };
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        std::hash::Hash::hash(&path, &mut h);
                        let dir = std::env::temp_dir().join("zwork-pictures");
                        let file = dir.join(format!("{:016x}.{ext}", std::hash::Hasher::finish(&h)));
                        match tokio::fs::create_dir_all(&dir).await {
                            Ok(()) => tokio::fs::write(&file, bytes).await.ok().map(|_| file),
                            Err(_) => None,
                        }
                    }
                    Err(_) => None,
                };
                let _ = tx.send((path, out)).await;
            });
            cx.spawn(async move |this, cx| {
                let Ok((path, file)) = rx.recv().await else { return };
                let _ = this.update(cx, |root, cx| {
                    let pic = file.map(Pic::Ready).unwrap_or(Pic::Failed);
                    root.files.0.borrow_mut().pics.insert(path, pic);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Opens a file in the user's own app, or shows it in its folder.
    pub(crate) fn open_file(&mut self, path: &str, reveal: bool, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let page = !reveal && is_web_page(path);
        let body = json!({ "path": path, "reveal": reveal });
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            // A web page zWork made is served by zWork, so its own CSS and pictures load
            // beside it (FileChip's htmlPageUrl). Files outside zWork's folders open as before.
            if page {
                let id = api.post("/api/files/page", json!({ "path": body["path"] })).await.ok().and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string));
                if let Some(id) = id {
                    let url = format!("{}/api/files/page/{}/", api.base(), crate::api::urlencode(&id));
                    if crate::open::open_url(&url).is_ok() {
                        return;
                    }
                }
            }
            let r = api.post("/api/files/open", body).await.map(|_| ()).map_err(|e| api_error_text(&e));
            let _ = tx.send(r).await;
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(msg)) = rx.recv().await {
                let _ = this.update(cx, |root, cx| {
                    root.toast(msg);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Pictures and file chips for what a finished reply made. Nothing while it streams.
    pub(crate) fn render_files(&self, msg: &UiMessage, p: &Palette, prefix: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if msg.streaming {
            return None;
        }
        let from_tools: Vec<String> = msg.tools.iter().filter_map(generated_image_path).collect();
        let named = reply_file_paths(&msg.text);
        let mut asked = named.clone();
        asked.extend(from_tools.iter().filter(|t| !named.contains(t)).cloned());
        self.ensure_files(&asked, &from_tools, cx);

        let mut names: Vec<String> = named.into_iter().filter(|n| self.files.exists(n)).collect();
        for t in &from_tools {
            if !names.contains(t) {
                names.push(t.clone());
            }
        }
        names.truncate(12);
        if names.is_empty() {
            return None;
        }
        let mut col = div().flex().flex_col().items_start().gap(px(8.)).w_full().mt(px(8.));
        for (i, path) in names.iter().enumerate() {
            let Some(Pic::Ready(file)) = self.files.pic(path).filter(|_| is_shown_image(path)) else { continue };
            // A made picture is captioned with what it was made from (React's ImageCard).
            let prompt = msg.tools.iter().find(|t| generated_image_path(t).as_deref() == Some(path.as_str())).and_then(|t| t.input.as_ref()?.get("prompt")?.as_str().map(str::to_string));
            let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
            let shown = file.clone();
            col = col.child(
                crate::ui::page::clickable(SharedString::from(format!("{prefix}_pic_{i}")), format!("View {name}"), p, cx, move |this, window, cx| {
                    this.open_lightbox(shown.clone(), name.clone(), prompt.clone(), window, cx)
                })
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .overflow_hidden()
                    .child(img(file).w(px(420.)).max_h(px(360.)).object_fit(ObjectFit::Contain)),
            );
        }
        let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(8.)).w_full();
        for (i, path) in names.iter().enumerate() {
            let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
            let (open, show) = (path.clone(), path.clone());
            let chip = div()
                .flex()
                .flex_row()
                .items_center()
                .max_w(px(360.))
                .child(
                    div()
                        .id(SharedString::from(format!("{prefix}_file_{i}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .min_w(px(0.))
                        .py(px(3.))
                        .pl(px(8.))
                        .pr(px(10.))
                        .rounded_l(px(6.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.paper_raised)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.overlay_hover))
                        .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.open_file(&open, false, cx)))
                        .child(widgets::icon(icon_for(&name), p.ink_muted, 14.))
                        .child(
                            div()
                                .min_w(px(0.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(name),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("{prefix}_reveal_{i}")))
                        .flex()
                        .items_center()
                        .self_stretch()
                        .px(px(6.))
                        .rounded_r(px(6.))
                        .border_1()
                        .border_l_0()
                        .border_color(p.line)
                        .bg(p.paper_raised)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.overlay_hover))
                        .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.open_file(&show, true, cx)))
                        .child(widgets::icon(IconName::FolderOpen, p.ink_faint, 14.)),
                );
            row = row.child(chip);
        }
        Some(col.child(row).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{generated_image_path, is_shown_image, is_web_page, local_link_path, looks_like_file, reply_file_paths};
    use crate::model::UiTool;

    fn tool(name: &str, ok: bool, done: bool, result: &str) -> UiTool {
        UiTool { name: name.into(), ok, done, result: Some(result.into()), ..Default::default() }
    }

    #[test]
    fn file_like_names() {
        for s in ["Report.docx", "~/Documents/Q3 Budget.xlsx", "/Users/a/out/chart.png", "./x.md", "../a/b.csv", r"C:\Users\a\x.pdf"] {
            assert!(looks_like_file(s), "{s}");
        }
        for s in ["", "foo", "1.5", "//server/share/x.docx", r"\\server\share\x.docx", "a//b.txt", "run `x`.sh", "a|b.txt", "x.123", ".env"] {
            assert!(!looks_like_file(s), "{s}");
        }
    }

    #[test]
    fn paths_come_from_code_spans_and_local_links() {
        let t = "Saved `Report.docx` and `Report.docx` again, see `not a file`.\n\
                 Also [the sheet](file:///Users/a/My%20Sheet.xlsx) and [web](https://x.com/a.pdf) and ![pic](/tmp/p.png).\n\
                 ```\n`inside.txt`\n```\nunclosed `half.txt";
        assert_eq!(reply_file_paths(t), vec!["Report.docx".to_string(), "/Users/a/My Sheet.xlsx".to_string()]);
    }

    #[test]
    fn windows_file_links_lose_the_leading_slash() {
        assert_eq!(local_link_path("file:///C:/Users/a/x.docx").as_deref(), Some("C:/Users/a/x.docx"));
        assert_eq!(local_link_path("C:%5CUsers%5Cx.docx").as_deref(), Some(r"C:\Users\x.docx"));
        assert_eq!(local_link_path("#top"), None);
        // A '%' next to a multi-byte character must not panic.
        assert_eq!(local_link_path("%a\u{e9}.txt").as_deref(), Some("%a\u{e9}.txt"));
        assert_eq!(local_link_path("mailto:a@b.c"), None);
    }

    #[test]
    fn generated_image_path_reads_the_tool_result() {
        let ok = tool("generate_image", true, true, r#"{"path":"/o/cat.png"}"#);
        assert_eq!(generated_image_path(&ok).as_deref(), Some("/o/cat.png"));
        assert_eq!(generated_image_path(&tool("generate_image", false, true, r#"{"path":"/o/cat.png"}"#)), None);
        assert_eq!(generated_image_path(&tool("generate_image", true, false, r#"{"path":"/o/cat.png"}"#)), None);
        assert_eq!(generated_image_path(&tool("generate_image", true, true, "not json")), None);
        assert_eq!(generated_image_path(&tool("generate_image", true, true, r#"{"path":""}"#)), None);
        assert_eq!(generated_image_path(&tool("read_file", true, true, r#"{"path":"/o/cat.png"}"#)), None);
    }

    #[test]
    fn only_decodable_pictures_are_shown() {
        assert!(is_shown_image("/a/b.PNG") && is_shown_image("x.webp"));
        assert!(!is_shown_image("x.svg") && !is_shown_image("x.docx"));
    }

    #[test]
    fn web_pages_are_html_files() {
        assert!(is_web_page("/a/Report.HTML") && is_web_page("site/index.htm"));
        assert!(!is_web_page("notes.md") && !is_web_page("html") && !is_web_page("a.html.zip"));
    }
}
