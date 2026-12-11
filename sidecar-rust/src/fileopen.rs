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

fn read_response(read: Read, headers: &[(axum::http::HeaderName, &'static str)]) -> axum::response::Response {
    match read {
        Read::Bytes(bytes) => {
            let mut res = bytes.into_response();
            for (k, v) in headers {
                res.headers_mut().insert(k.clone(), axum::http::HeaderValue::from_static(v));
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
    read_response(read_capped(p).await, &[(axum::http::header::CONTENT_TYPE, mime)])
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
/// chart library from a CDN), but it can't fetch, post forms, open the
/// backend, or reach the app: `sandbox` without allow-same-origin gives it an
/// opaque origin, even if someone opens the URL outside the iframe.
const HTML_PAGE_CSP: &str = "default-src 'none'; script-src 'unsafe-inline' https:; style-src 'unsafe-inline' https:; \
     img-src data: blob: https:; font-src data: https:; media-src data: blob: https:; connect-src 'none'; \
     form-action 'none'; base-uri 'none'; sandbox allow-scripts; \
     frame-ancestors 'self' tauri://localhost http://tauri.localhost http://localhost:* http://127.0.0.1:*";

/// Page ids handed out this run, newest last. A short list: the app asks for
/// a fresh id each time it opens a page.
static PAGES: std::sync::Mutex<Vec<(String, PathBuf)>> = std::sync::Mutex::new(Vec::new());
const PAGES_KEPT: usize = 32;

fn is_html(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// Token-protected: gives the app an id for a web page zWork made.
pub async fn html_page_id(Json(body): Json<OpenFileBody>) -> axum::response::Response {
    let Some(p) = previewable(&body.path).filter(|p| is_html(p)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    pages.push((id.clone(), p));
    let extra = pages.len().saturating_sub(PAGES_KEPT);
    pages.drain(..extra);
    Json(json!({ "id": id })).into_response()
}

/// The page route skips the token (see `is_html_page_route`): it serves only
/// files the app named through `html_page_id`, read fresh each time.
pub async fn html_page(axum::extract::Path(id): axum::extract::Path<String>) -> axum::response::Response {
    let found = PAGES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == id).map(|(_, p)| p.clone());
    let Some(p) = found.filter(|p| previewable(&p.to_string_lossy()).is_some()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    use axum::http::header;
    read_response(
        read_capped(p).await,
        &[
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, HTML_PAGE_CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
    )
}

/// The one file route an iframe loads without the token: a well-formed page id.
pub fn is_html_page_route(path: &str) -> bool {
    path.strip_prefix("/api/files/page/")
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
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
        for p in ["/api/files/page/../settings.json", "/api/files/page/", "/api/files/page/0123456789abcdef0123456789abcdeg", "/api/files/stat"] {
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
}
