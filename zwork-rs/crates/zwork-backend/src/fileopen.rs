//! Open a file the agent made in the user's own app (Excel, Word, Preview…),
//! or show it in Finder / Explorer. Backs the file chips in chat replies.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

/// File types a click opens straight in the user's app. Anything else (apps,
/// scripts, installers, disk images, shortcuts, files with no extension,
/// which macOS runs in Terminal when they are executable) is shown in the
/// folder instead, so a click on a chip never runs code. An allowlist, because
/// every OS keeps adding runnable types that a blocklist misses.
const OPENABLE: &[&str] = &[
    // Documents
    "pdf", "doc", "docx", "rtf", "odt", "pages", "txt", "md", "markdown", "log", "epub",
    // Spreadsheets and data
    "xls", "xlsx", "ods", "numbers", "csv", "tsv", "json", "xml", "yaml", "yml", "toml",
    // Slides
    "ppt", "pptx", "odp", "key",
    // Pictures
    "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "bmp", "tif", "tiff", "svg",
    // Audio and video
    "mp3", "wav", "m4a", "aac", "flac", "ogg", "mp4", "m4v", "mov", "webm",
    // Web pages zWork makes (opened in the browser's file sandbox)
    "html", "htm",
];

#[derive(Deserialize)]
pub struct OpenFileBody {
    pub path: String,
    #[serde(default)]
    pub reveal: bool,
}

/// Resolves a path as the agent wrote it: `~` is home, relative is the
/// workspace (the backend's working directory).
fn resolve(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim().trim_matches('`').trim_matches('"').trim_matches('\'');
    if raw.is_empty() || is_network_path(raw) {
        return None;
    }
    let p = if let Some(rest) = raw.strip_prefix("~/") {
        dirs::home_dir()?.join(rest)
    } else {
        PathBuf::from(raw)
    };
    if p.is_absolute() {
        return p.canonicalize().ok();
    }
    // The agent often names a deliverable bare ("Report.docx"); those live in outputs/.
    std::env::current_dir().ok()?.join(&p).canonicalize().ok()
        .or_else(|| crate::paths::workspace_outputs_dir().join(&p).canonicalize().ok())
}

/// `\\server\share\…`, `//server/share/…` or `\\?\UNC\…`. Even looking such
/// a path up makes Windows connect to that server and offer the user's
/// sign-in, so it is refused before anything touches the disk. A local drive
/// in long form (`\\?\C:\…`) is fine.
fn is_network_path(raw: &str) -> bool {
    let r = raw.replace('/', "\\");
    if let Some(rest) = r.strip_prefix(r"\\?\").or_else(|| r.strip_prefix(r"\\.\")) {
        let b = rest.as_bytes();
        return !(b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':');
    }
    r.starts_with(r"\\")
}

/// Whether a click may open `p` in its app; everything else is revealed.
fn opens_directly(p: &Path) -> bool {
    p.is_file()
        && !p.to_string_lossy().contains(".app/")
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| OPENABLE.contains(&e.to_ascii_lowercase().as_str()))
}

/// canonicalize() gives Windows' long `\\?\C:\…` form, which Explorer doesn't open; turn it back into a normal path.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn plain_windows_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
    }
}

pub(crate) fn launch(p: &Path, reveal: bool) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        if reveal {
            c.arg("-R");
        }
        c.arg(p);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let p = plain_windows_path(p);
        let mut c = Command::new("explorer");
        if reveal {
            // Explorer wants `/select,"C:\a b\x.png"`; .arg() would quote the whole thing and it would miss.
            c.raw_arg(format!("/select,\"{p}\""));
        } else {
            c.arg(&p);
        }
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(if reveal { p.parent().unwrap_or(p) } else { p });
        c
    };
    cmd.spawn().map(|_| ())
}

pub async fn open_file(Json(body): Json<OpenFileBody>) -> impl IntoResponse {
    let Some(path) = resolve(&body.path) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "That file isn't there anymore. It may have been moved or deleted." })),
        );
    };
    let reveal = body.reveal || !opens_directly(&path);
    match launch(&path, reveal) {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "path": path.display().to_string(), "revealed": reveal })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Couldn't open the file: {e}") })),
        ),
    }
}

/// What `output_file` serves, by extension: pictures, and text the preview
/// shows as Markdown, a table or plain text. Anything else opens in its app.
fn preview_mime(p: &Path) -> Option<&'static str> {
    Some(match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "md" | "markdown" | "txt" | "log" | "csv" | "tsv" | "json" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

/// Bigger files open in their app instead.
const PREVIEW_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// A file zWork made that the preview may show: inside zWork's workspace
/// (outputs included) only. Not the backend's working folder: started from a
/// terminal that can be the home folder, settings included.
fn previewable(raw: &str) -> Option<PathBuf> {
    let root = crate::paths::workspace_root().canonicalize().ok()?;
    resolve(raw).filter(|p| p.is_file() && p.starts_with(&root))
}

enum Read {
    Bytes(Vec<u8>),
    TooBig,
    Missing,
}

/// Reads at most PREVIEW_MAX_BYTES, off the async threads. The limit holds
/// even if the file grows between a size check and the read.
async fn read_capped(p: PathBuf) -> Read {
    tokio::task::spawn_blocking(move || {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        let read = std::fs::File::open(&p).and_then(|f| f.take(PREVIEW_MAX_BYTES + 1).read_to_end(&mut bytes));
        match read {
            Err(_) => Read::Missing,
            Ok(n) if n as u64 > PREVIEW_MAX_BYTES => Read::TooBig,
            Ok(_) => Read::Bytes(bytes),
        }
    })
    .await
    .unwrap_or(Read::Missing)
}

fn read_response(read: Read, headers: Vec<(axum::http::HeaderName, axum::http::HeaderValue)>) -> axum::response::Response {
    match read {
        Read::Bytes(bytes) => {
            let mut res = bytes.into_response();
            for (k, v) in headers {
                res.headers_mut().insert(k, v); // insert, not append: replaces the default content type
            }
            res
        }
        Read::TooBig => StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        Read::Missing => StatusCode::NOT_FOUND.into_response(),
    }
}

/// The bytes of a file zWork made, for the image card and the file preview in
/// chat: only files `previewable` allows, and only the types `preview_mime` lists.
pub async fn output_file(Json(body): Json<OpenFileBody>) -> axum::response::Response {
    let Some((p, mime)) = previewable(&body.path).and_then(|p| preview_mime(&p).map(|m| (p, m))) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    read_response(read_capped(p).await, vec![(axum::http::header::CONTENT_TYPE, axum::http::HeaderValue::from_static(mime))])
}

// ---- Web pages ----
//
// An iframe can't send the session token, so a web page the agent made is
// shown in two steps: the app (with the token) asks for a page id, then the
// iframe loads /api/files/page/<id> without it. The id is random and only
// names a file the app asked for; the page itself runs sandboxed with no
// access to the app, the backend or the user's files.

/// What a previewed page may do. Its scripts and styles run, and it may load
/// pictures, fonts, scripts and styles from the web (reports often use a
/// chart library from a CDN) and from its own folder, but it can't fetch, post
/// forms, open the backend, or reach the app: `sandbox` without
/// allow-same-origin gives it an opaque origin, even if someone opens the URL
/// outside the iframe. `{own}` is this page's folder URL (or nothing).
fn html_page_csp(own: &str) -> String {
    format!(
        "default-src 'none'; script-src 'unsafe-inline' https: {own}; style-src 'unsafe-inline' https: {own}; \
         img-src data: blob: https: {own}; font-src data: https: {own}; media-src data: blob: https: {own}; connect-src 'none'; \
         form-action 'none'; base-uri 'none'; sandbox allow-scripts; \
         frame-ancestors 'self' tauri://localhost http://tauri.localhost http://localhost:* http://127.0.0.1:*"
    )
}

/// A page's folder, `http://<host>/api/files/page/<id>/`, for its CSP. Not
/// `'self'`: a sandboxed page has no origin of its own, and the path keeps it
/// to this one page's files. `<host>` is the address the iframe loaded the
/// page from: the request's Host, or in development the Vite server's, which
/// its proxy passes on as X-Forwarded-Host (`xfwd` in vite.config.ts). Only
/// `127.0.0.1:<port>` or `localhost:<port>`; anything else gets no source, so
/// the page shows without its folder's files.
fn page_folder_source(id: &str, headers: &axum::http::HeaderMap) -> String {
    let loopback = |v: &axum::http::HeaderValue| {
        let host = v.to_str().ok()?;
        let (name, port) = host.split_once(':')?;
        let ok = matches!(name, "127.0.0.1" | "localhost") && !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit());
        ok.then(|| host.to_string())
    };
    let forwarded = headers.get("x-forwarded-host");
    let host = match forwarded {
        Some(v) => loopback(v),
        None => headers.get(axum::http::header::HOST).and_then(loopback),
    };
    host.map(|h| format!("http://{h}/api/files/page/{id}/")).unwrap_or_default()
}

fn page_headers(content_type: &'static str, id: &str, req: &axum::http::HeaderMap) -> Vec<(axum::http::HeaderName, axum::http::HeaderValue)> {
    use axum::http::{header, HeaderValue};
    let csp = html_page_csp(&page_folder_source(id, req));
    vec![
        (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
        (header::CONTENT_SECURITY_POLICY, HeaderValue::from_str(&csp).unwrap_or(HeaderValue::from_static("sandbox"))),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        (header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ]
}

/// Page ids handed out this run, newest last. A short list: the app asks for
/// a fresh id each time it opens a page.
static PAGES: std::sync::Mutex<Vec<(String, PathBuf)>> = std::sync::Mutex::new(Vec::new());
const PAGES_KEPT: usize = 32;

fn is_html(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// Token-protected: gives the app an id for a web page zWork made. A page
/// too big to show gets no id, so the app opens it in the browser instead.
pub async fn html_page_id(Json(body): Json<OpenFileBody>) -> axum::response::Response {
    let Some(p) = previewable(&body.path).filter(|p| is_html(p)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if std::fs::metadata(&p).map_or(true, |m| m.len() > PREVIEW_MAX_BYTES) {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    pages.push((id.clone(), p));
    let extra = pages.len().saturating_sub(PAGES_KEPT);
    pages.drain(..extra);
    Json(json!({ "id": id })).into_response()
}

/// The page an id names, if it's still a file zWork's workspace holds.
fn page_for(id: &str) -> Option<PathBuf> {
    let found = PAGES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| k == id).map(|(_, p)| p.clone());
    found.filter(|p| previewable(&p.to_string_lossy()).is_some())
}

/// The page route skips the token (see `is_html_page_route`): it serves only
/// files the app named through `html_page_id`, read fresh each time. The app
/// loads it as `/api/files/page/<id>/`, so links like `./style.css` land on
/// `html_page_file` below.
pub async fn html_page(axum::extract::Path(id): axum::extract::Path<String>, req: axum::http::HeaderMap) -> axum::response::Response {
    let Some(p) = page_for(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    read_response(read_capped(p).await, page_headers("text/html; charset=utf-8", &id, &req))
}

/// A file a page links to, at `/api/files/page/<id>/<path>`: only inside the
/// page's own folder (subfolders too), only the types `page_file_mime` lists,
/// with the page's CSP.
pub async fn html_page_file(
    axum::extract::Path((id, rel)): axum::extract::Path<(String, String)>,
    req: axum::http::HeaderMap,
) -> axum::response::Response {
    let found = page_for(&id)
        .and_then(|page| page_file(&page, &rel))
        .filter(|f| previewable(&f.to_string_lossy()).is_some())
        .and_then(|f| page_file_mime(&f).map(|m| (f, m)));
    let Some((f, mime)) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };
    read_response(read_capped(f).await, page_headers(mime, &id, &req))
}

/// `rel` (already percent-decoded by the router) inside the folder that holds
/// `page`. No `..`, no hidden files or folders, no drive letters, and after
/// symlinks are followed the file must still be inside that folder, under no
/// hidden name (a link into `.hidden/`, or a Windows short name like
/// `SECRET~1` for `.secret`). A page at the workspace root gets only the
/// files beside it, not the workspace's folders (uploads and the rest).
fn page_file(page: &Path, rel: &str) -> Option<PathBuf> {
    let dir = page.parent()?.canonicalize().ok()?;
    let mut p = dir.clone();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            s if s.starts_with('.') || s.contains(':') || s.contains('\0') => return None,
            s => p.push(s),
        }
    }
    let p = p.canonicalize().ok()?;
    let inside = p.strip_prefix(&dir).ok()?;
    let hidden = inside.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    let at_root = crate::paths::workspace_root().canonicalize().is_ok_and(|root| root == dir);
    let too_deep = at_root && inside.components().count() > 1;
    (p.is_file() && !hidden && !too_deep).then_some(p)
}

/// What a page may load from its folder, by extension.
fn page_file_mime(p: &Path) -> Option<&'static str> {
    Some(match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    })
}

/// The file routes an iframe loads without the token: a well-formed page id,
/// alone or followed by a path inside the page's folder.
pub fn is_html_page_route(path: &str) -> bool {
    path.strip_prefix("/api/files/page/").is_some_and(|rest| {
        let id = rest.split_once('/').map_or(rest, |(id, _)| id);
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// Which of `paths` exist, so the UI only turns real files into chips.
#[derive(Deserialize)]
pub struct StatBody {
    pub paths: Vec<String>,
}

pub async fn stat_files(Json(body): Json<StatBody>) -> impl IntoResponse {
    let existing: Vec<&String> = body
        .paths
        .iter()
        .take(200)
        .filter(|p| resolve(p).is_some_and(|r| r.is_file()))
        .collect();
    Json(json!({ "existing": existing }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_long_paths_become_plain() {
        assert_eq!(plain_windows_path(Path::new(r"\\?\C:\Users\a b\x.png")), r"C:\Users\a b\x.png");
        assert_eq!(plain_windows_path(Path::new(r"\\?\UNC\server\share\x.png")), r"\\server\share\x.png");
        assert_eq!(plain_windows_path(Path::new(r"C:\x.png")), r"C:\x.png");
    }

    #[test]
    fn only_documents_and_media_open_directly() {
        let dir = std::env::temp_dir().join(format!("zwork-open-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Foo.app/Contents")).unwrap();
        let touch = |name: &str| {
            let p = dir.join(name);
            std::fs::write(&p, "x").unwrap();
            p
        };
        for name in ["report.xlsx", "Notes.MD", "chart.png", "deck.pptx"] {
            assert!(opens_directly(&touch(name)), "{name} should open");
        }
        for name in [
            "run.command", "clean.PY", "invoice.hta", "setup.cpl", "disk.iso", "profile.mobileconfig",
            "macro.docm", "payload", "report.pdf.scr", "Foo.app/Contents/readme.txt",
        ] {
            assert!(!opens_directly(&touch(name)), "{name} should be revealed, not opened");
        }
        assert!(!opens_directly(&dir.join("Foo.app")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn network_paths_are_refused_before_any_lookup() {
        for p in [r"\\evil.example\share\a.docx", "//evil.example/share/a.docx", r"\\?\UNC\evil\s\a.docx", r"/\evil\a.docx"] {
            assert!(is_network_path(p), "{p}");
            assert!(resolve(p).is_none(), "{p}");
        }
        assert!(!is_network_path("/Users/me/Report.docx"));
        assert!(!is_network_path(r"C:\Users\me\Report.docx"));
        assert!(!is_network_path(r"\\?\C:\Users\me\Report.docx"));
        assert!(is_network_path(r"\\.\pipe\x"));
        assert!(!is_network_path("Report.docx"));
    }

    #[test]
    fn missing_files_do_not_resolve() {
        assert!(resolve("definitely/not/here.xlsx").is_none());
        assert!(resolve("").is_none());
    }

    #[test]
    fn previews_only_pictures_and_text() {
        for (name, want) in [("a.PNG", Some("image/png")), ("r.md", Some("text/plain; charset=utf-8")), ("t.csv", Some("text/plain; charset=utf-8"))] {
            assert_eq!(preview_mime(Path::new(name)), want, "{name}");
        }
        for name in ["page.html", "run.sh", "Report.docx", "noext"] {
            assert_eq!(preview_mime(Path::new(name)), None, "{name}");
        }
    }

    #[test]
    fn only_page_ids_skip_the_token() {
        assert!(is_html_page_route("/api/files/page/0123456789abcdef0123456789abcdef"));
        assert!(is_html_page_route("/api/files/page/0123456789abcdef0123456789abcdef/"));
        assert!(is_html_page_route("/api/files/page/0123456789abcdef0123456789abcdef/img/a.png"));
        for p in ["/api/files/page/../settings.json", "/api/files/page/", "/api/files/page/0123456789abcdef0123456789abcdeg", "/api/files/page/x/style.css", "/api/files/stat"] {
            assert!(!is_html_page_route(p), "{p}");
        }
        assert!(is_html(Path::new("Report.HTML")) && is_html(Path::new("a.htm")) && !is_html(Path::new("a.svg")));
    }

    #[tokio::test]
    async fn reads_stop_past_the_limit() {
        let f = std::env::temp_dir().join(format!("zwork-cap-{}.txt", uuid::Uuid::new_v4().simple()));
        std::fs::write(&f, "small").unwrap();
        assert!(matches!(read_capped(f.clone()).await, Read::Bytes(b) if b == b"small"));
        std::fs::File::create(&f).unwrap().set_len(PREVIEW_MAX_BYTES + 1).unwrap();
        assert!(matches!(read_capped(f.clone()).await, Read::TooBig));
        let _ = std::fs::remove_file(&f);
        assert!(matches!(read_capped(f).await, Read::Missing));
    }

    #[test]
    fn bare_names_find_the_outputs_folder() {
        // The outputs folder sits under ZWORK_HOME, which other tests move; use our own, not the real one.
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-fileopen-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);
        let name = "zwork-test-report.txt";
        let f = crate::paths::workspace_outputs_dir().join(name);
        std::fs::write(&f, "x").unwrap();
        let (got, want) = (resolve(name), f.canonicalize().ok());
        match prev {
            Some(v) => std::env::set_var("ZWORK_HOME", v),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
        assert!(want.is_some() && got == want, "{got:?} != {want:?}");
    }

    /// A workspace under a temp ZWORK_HOME: `site/page.html` with `style.css`
    /// and `img/a.png` next to it, `secret.txt` in the workspace above it, and
    /// `settings.json` outside the workspace. Returns (home, page).
    fn page_fixture() -> (PathBuf, PathBuf) {
        let home = std::env::temp_dir().join(format!("zwork-page-{}", uuid::Uuid::new_v4().simple()));
        let site = home.join("workspace/site");
        std::fs::create_dir_all(site.join("img")).unwrap();
        std::fs::create_dir_all(site.join(".hidden")).unwrap();
        std::fs::write(site.join("page.html"), "<link rel=stylesheet href=./style.css>").unwrap();
        std::fs::write(site.join("style.css"), "h1{color:green}").unwrap();
        std::fs::write(site.join("img/a.png"), "png").unwrap();
        std::fs::write(site.join(".env"), "KEY=x").unwrap();
        std::fs::write(site.join(".hidden/b.css"), "x").unwrap();
        std::fs::write(home.join("workspace/secret.txt"), "secret").unwrap();
        std::fs::write(home.join("settings.json"), "{}").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.join("settings.json"), site.join("out.css")).unwrap();
            std::os::unix::fs::symlink(home.join("workspace"), site.join("up")).unwrap();
            std::os::unix::fs::symlink(site.join("style.css"), site.join("alias.css")).unwrap();
            std::os::unix::fs::symlink(site.join(".hidden/b.css"), site.join("ok.css")).unwrap();
        }
        let page = site.join("page.html").canonicalize().unwrap();
        (home, page)
    }

    #[test]
    fn page_files_stay_in_the_pages_folder() {
        let (home, page) = page_fixture();
        let dir = page.parent().unwrap().to_path_buf();
        assert_eq!(page_file(&page, "style.css"), Some(dir.join("style.css")));
        assert_eq!(page_file(&page, "./img/a.png"), Some(dir.join("img/a.png")));
        assert_eq!(page_file(&page, "/style.css"), Some(dir.join("style.css")));
        for rel in [
            "../secret.txt", "../../settings.json", "img/../../secret.txt", "..\\secret.txt", "..",
            ".env", ".hidden/b.css", "img", "", "missing.css", "C:/Windows/win.ini", "/etc/passwd",
        ] {
            assert_eq!(page_file(&page, rel), None, "{rel}");
        }
        #[cfg(unix)]
        {
            // Symlinks are followed before the check: out of the folder is refused, within it is fine.
            assert_eq!(page_file(&page, "out.css"), None);
            assert_eq!(page_file(&page, "up/secret.txt"), None);
            assert_eq!(page_file(&page, "alias.css"), Some(dir.join("style.css")));
            // A plain name that leads into a hidden folder is refused too.
            assert_eq!(page_file(&page, "ok.css"), None);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_page_at_the_workspace_root_gets_only_the_files_beside_it() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let (home, _) = page_fixture();
        std::env::set_var("ZWORK_HOME", &home);
        let ws = home.join("workspace");
        std::fs::create_dir_all(ws.join("uploads")).unwrap();
        std::fs::write(ws.join("uploads/passport.png"), "png").unwrap();
        std::fs::write(ws.join("report.html"), "<img src=uploads/passport.png>").unwrap();
        std::fs::write(ws.join("chart.png"), "png").unwrap();
        let page = ws.join("report.html").canonicalize().unwrap();
        let root = page.parent().unwrap().to_path_buf();

        let (beside, nested, sub_page) = (
            page_file(&page, "chart.png"),
            [page_file(&page, "uploads/passport.png"), page_file(&page, "site/style.css")],
            page_file(&home.join("workspace/site/page.html"), "img/a.png"),
        );
        match prev {
            Some(v) => std::env::set_var("ZWORK_HOME", v),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(beside, Some(root.join("chart.png")));
        assert_eq!(nested, [None, None]);
        // A page in a folder of its own still gets that folder's subfolders.
        assert!(sub_page.is_some_and(|p| p.ends_with("site/img/a.png")));
    }

    #[test]
    fn the_csp_names_only_this_pages_folder() {
        use axum::http::{HeaderMap, HeaderValue};
        let req = |pairs: &[(&'static str, &'static str)]| {
            let mut h = HeaderMap::new();
            for (k, v) in pairs {
                h.insert(*k, HeaderValue::from_static(v));
            }
            h
        };
        let csp = html_page_csp(&page_folder_source("abc", &req(&[("host", "127.0.0.1:8799")])));
        assert!(csp.contains("style-src 'unsafe-inline' https: http://127.0.0.1:8799/api/files/page/abc/;"), "{csp}");
        assert!(csp.contains("connect-src 'none'") && csp.contains("sandbox allow-scripts") && !csp.contains("'self';"));
        // Through the Vite dev proxy the iframe's address arrives as X-Forwarded-Host.
        let dev = req(&[("host", "127.0.0.1:8799"), ("x-forwarded-host", "localhost:1499")]);
        assert_eq!(page_folder_source("abc", &dev), "http://localhost:1499/api/files/page/abc/");
        // Anything but loopback with a numeric port gets no source at all.
        for bad in [
            req(&[("host", "evil.com:80")]), req(&[("host", "127.0.0.1")]), req(&[("host", "localhost:*")]),
            req(&[("host", "127.0.0.1:8799 https:")]), req(&[("host", "127.0.0.1:8799"), ("x-forwarded-host", "evil.com:1")]),
            req(&[("host", "localhost:123456")]), HeaderMap::new(),
        ] {
            assert_eq!(page_folder_source("abc", &bad), "", "{bad:?}");
        }
    }

    /// Sends a raw request, so the path reaches the router exactly as written
    /// (a browser or HTTP client would fold `%2e%2e` away first).
    async fn raw_get(addr: std::net::SocketAddr, path: &str) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        (out[9..12].parse().unwrap(), out)
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn page_routes_refuse_traversal_however_it_is_spelled() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let (home, page) = page_fixture();
        std::env::set_var("ZWORK_HOME", &home);

        let res = html_page_id(Json(OpenFileBody { path: page.to_string_lossy().into(), reveal: false })).await;
        let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        let id = serde_json::from_slice::<serde_json::Value>(&body).unwrap()["id"].as_str().unwrap().to_string();
        let app = axum::Router::new()
            .route("/api/files/page/:page_id", axum::routing::get(html_page))
            .route("/api/files/page/:page_id/", axum::routing::get(html_page))
            .route("/api/files/page/:page_id/*path", axum::routing::get(html_page_file));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let base = format!("/api/files/page/{id}");
        let (status, page_res) = raw_get(addr, &format!("{base}/")).await;
        assert_eq!(status, 200);
        assert!(page_res.contains(&format!("script-src 'unsafe-inline' https: http://{addr}{base}/;")), "{page_res}");
        let (status, css) = raw_get(addr, &format!("{base}/style.css")).await;
        assert_eq!(status, 200);
        assert!(!css.contains("octet-stream") && css.contains("text/css") && css.contains("connect-src 'none'") && css.ends_with("h1{color:green}"), "{css}");
        assert_eq!(raw_get(addr, &format!("{base}/img%2Fa.png")).await.0, 200);
        for evil in [
            "../secret.txt", "%2e%2e/secret.txt", "%2E%2E%2Fsecret.txt", "img/%2e%2e/%2e%2e/secret.txt",
            "%2e%2e%2f%2e%2e%2fsettings.json", "..%5csecret.txt", "%2fetc%2fpasswd", ".env", "%2eenv", "out.css",
            "up/secret.txt", "page.html%00.css",
        ] {
            let (status, res) = raw_get(addr, &format!("{base}/{evil}")).await;
            assert_ne!(status, 200, "{evil}: {res}");
            assert!(!res.contains("secret") && !res.contains("{}"), "{evil}: {res}");
        }
        // Another id, or none at all, gets nothing.
        assert_eq!(raw_get(addr, &format!("/api/files/page/{}/style.css", "0".repeat(32))).await.0, 404);

        // Too big to show: no id, so the app opens it in the browser instead.
        std::fs::File::create(&page).unwrap().set_len(PREVIEW_MAX_BYTES + 1).unwrap();
        let res = html_page_id(Json(OpenFileBody { path: page.to_string_lossy().into(), reveal: false })).await;
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);

        match prev {
            Some(v) => std::env::set_var("ZWORK_HOME", v),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}
