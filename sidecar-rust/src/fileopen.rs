//! Open a file the agent made in the user's own app (Excel, Word, Preview…),
//! or show it in Finder / Explorer. Backs the file chips in chat replies.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Extensions that would run something when "opened". These are revealed in
/// the file manager instead, so a click on a chip never executes code.
const RUNNABLE: &[&str] = &[
    "app", "command", "sh", "bash", "zsh", "fish", "tool", "terminal", "workflow", "scpt",
    "applescript", "pkg", "mpkg", "dmg", "exe", "bat", "cmd", "com", "msi", "ps1", "vbs",
    "js", "jar", "py", "rb", "pl", "appimage", "desktop", "run", "bin", "lnk", "url",
    "webloc", "inetloc", "fileloc", "reg", "scr",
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
    if raw.is_empty() {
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

fn is_runnable(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| RUNNABLE.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
        || p.to_string_lossy().contains(".app/")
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
    let reveal = body.reveal || path.is_dir() || is_runnable(&path);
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

/// The bytes of an image zWork made, for the image card in chat. Only image
/// files inside the workspace outputs folder are served.
pub async fn output_image(Json(body): Json<OpenFileBody>) -> axum::response::Response {
    let outputs = crate::paths::workspace_outputs_dir().canonicalize().ok();
    let found = resolve(&body.path).filter(|p| outputs.as_ref().is_some_and(|o| p.starts_with(o)));
    let mime = found.as_ref().and_then(|p| p.extension()?.to_str().map(str::to_ascii_lowercase)).and_then(|e| match e.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    });
    match (found, mime) {
        (Some(p), Some(mime)) => match std::fs::read(&p) {
            Ok(bytes) => ([(axum::http::header::CONTENT_TYPE, mime)], bytes).into_response(),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        },
        _ => StatusCode::NOT_FOUND.into_response(),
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
    fn scripts_and_apps_are_revealed_not_run() {
        assert!(is_runnable(Path::new("/tmp/x/run.command")));
        assert!(is_runnable(Path::new("/tmp/x/clean.PY")));
        assert!(is_runnable(Path::new("/Applications/Foo.app/Contents/MacOS/foo")));
        assert!(!is_runnable(Path::new("/tmp/x/report.xlsx")));
        assert!(!is_runnable(Path::new("/tmp/x/notes.md")));
    }

    #[test]
    fn missing_files_do_not_resolve() {
        assert!(resolve("definitely/not/here.xlsx").is_none());
        assert!(resolve("").is_none());
    }

    #[test]
    fn bare_names_find_the_outputs_folder() {
        let name = format!("zwork-test-{}.txt", std::process::id());
        let f = crate::paths::workspace_outputs_dir().join(&name);
        std::fs::write(&f, "x").unwrap();
        let (got, want) = (resolve(&name), f.canonicalize().ok());
        let _ = std::fs::remove_file(&f);
        assert!(want.is_some() && got == want);
    }
}
