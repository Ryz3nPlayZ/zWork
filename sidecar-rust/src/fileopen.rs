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

/// The bytes of a file zWork made, for the image card and the file preview in
/// chat. Only files in zWork's workspace (outputs included) or the folder it
/// works in are served, and only the types `preview_mime` lists.
pub async fn output_file(Json(body): Json<OpenFileBody>) -> axum::response::Response {
    let roots: Vec<PathBuf> = [Some(crate::paths::workspace_root()), std::env::current_dir().ok()]
        .into_iter()
        .flatten()
        .filter_map(|r| r.canonicalize().ok())
        .collect();
    let found = resolve(&body.path).filter(|p| p.is_file() && roots.iter().any(|r| p.starts_with(r)));
    let Some((p, mime)) = found.and_then(|p| preview_mime(&p).map(|m| (p, m))) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if std::fs::metadata(&p).map_or(true, |m| m.len() > PREVIEW_MAX_BYTES) {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    match std::fs::read(&p) {
        Ok(bytes) => ([(axum::http::header::CONTENT_TYPE, mime)], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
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
