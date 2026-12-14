//! Pairing for zWork's Chrome extension. The desktop app shows a short code
//! (GET /api/extension/pair-code, behind the app token); the user types it
//! into the extension's side panel, which trades it (POST /api/extension/pair)
//! for a lasting key. That key opens /ws and the chat routes the panel uses,
//! so a website or another program on the computer can't pose as the extension.

use axum::{http::StatusCode, response::IntoResponse, Json};
use rand::Rng;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CODE_TTL: Duration = Duration::from_secs(600);
const MAX_TRIES: u32 = 5;

struct Pending {
    code: String,
    made: Instant,
    tries: u32,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

fn key_path() -> PathBuf {
    crate::paths::home_dir().join("chrome-extension.key")
}

/// shortcut: one paired Chrome profile; pairing another replaces it. Keep a list if people ask for two.
pub fn paired_key() -> Option<String> {
    let k = std::fs::read_to_string(key_path()).ok()?.trim().to_string();
    (k.len() >= 32).then_some(k)
}

pub fn key_ok(provided: Option<&str>) -> bool {
    provided.is_some_and(|p| paired_key().is_some_and(|k| k == p))
}

/// Whether a request path is one the side panel may call with its key.
pub fn panel_route(path: &str) -> bool {
    path == "/api/chat/stream" || path == "/api/providers" || path.starts_with("/api/chats/")
}

pub async fn pair_code() -> impl IntoResponse {
    let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
    *PENDING.lock().unwrap() = Some(Pending { code: code.clone(), made: Instant::now(), tries: 0 });
    Json(json!({ "code": code, "expires_in": CODE_TTL.as_secs(), "extension_dir": refreshed().await }))
}

/// The extension folder the app ships (inside the app, so it changes place and
/// content with every update, and a copy dragged out of a download or an old
/// app is stale for good).
fn bundled_dir() -> Option<PathBuf> {
    let exe_resources = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.join("Resources")));
    [std::env::var_os("ZWORK_RESOURCES").map(PathBuf::from), exe_resources]
        .into_iter()
        .flatten()
        .map(|r| r.join("extension"))
        .chain([crate::paths::repo_root().join("app/src-tauri/extension")])
        .find(|d| d.join("manifest.json").exists())
}

/// Makes `to` hold exactly the files of `from`, writing only what differs.
/// Symlinks in `from` are skipped. Each file is written under a temp name and
/// renamed, so Chrome never reads a half-written file.
fn sync_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let mut keep = std::collections::HashSet::new();
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?; // does not follow a symlink
        if kind.is_symlink() {
            continue;
        }
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        keep.insert(entry.file_name());
        if kind.is_dir() {
            sync_dir(&src, &dst)?;
        } else {
            let bytes = std::fs::read(&src)?;
            if std::fs::read(&dst).ok().as_deref() != Some(bytes.as_slice()) {
                let mut tmp = dst.clone().into_os_string();
                tmp.push(".tmp");
                std::fs::write(&tmp, bytes)?;
                std::fs::rename(&tmp, &dst)?;
            }
        }
    }
    for entry in std::fs::read_dir(to)? {
        let entry = entry?;
        if !keep.contains(&entry.file_name()) {
            let path = entry.path();
            if entry.file_type()?.is_dir() { std::fs::remove_dir_all(path)?; } else { std::fs::remove_file(path)?; }
        }
    }
    Ok(())
}

/// Copies `bundled` into `copy` and returns the folder to hand out: the copy,
/// or the bundled folder itself if the copy can't be made. None without a bundle.
fn refresh_into(bundled: Option<PathBuf>, copy: &std::path::Path) -> Option<PathBuf> {
    // One sync at a time: startup, pairing and a Settings click can overlap.
    static SYNC: Mutex<()> = Mutex::new(());
    let _one_at_a_time = SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let bundled = bundled?;
    match sync_dir(&bundled, copy) {
        Ok(()) => Some(copy.to_path_buf()),
        Err(e) => {
            tracing::warn!("could not copy the Chrome extension to {}: {e}", copy.display());
            Some(bundled)
        }
    }
}

/// The folder people load into Chrome: a copy in zWork's own data folder that
/// the app brings up to date on every start. It stays put across app updates,
/// so once Chrome loads it, reloading the extension there picks up the new
/// version. Blocking file work: call it from `spawn_blocking` in async code.
pub fn refresh_extension_copy() -> Option<PathBuf> {
    refresh_into(bundled_dir(), &crate::paths::home_dir().join("chrome-extension"))
}

pub(crate) async fn refreshed() -> Option<PathBuf> {
    tokio::task::spawn_blocking(refresh_extension_copy).await.ok().flatten()
}

/// The folder to show people, for the "load it into Chrome" and the
/// "out of date" steps in Settings.
pub async fn folder() -> impl IntoResponse {
    Json(json!({ "extension_dir": refreshed().await }))
}

#[derive(Deserialize)]
pub struct PairBody {
    code: String,
}

pub async fn pair(Json(body): Json<PairBody>) -> impl IntoResponse {
    let typed: String = body.code.chars().filter(char::is_ascii_digit).collect();
    let mut pending = PENDING.lock().unwrap();
    let refuse = |msg: &str| (StatusCode::BAD_REQUEST, Json(json!({ "error": msg })));
    let Some(p) = pending.as_mut().filter(|p| p.made.elapsed() < CODE_TTL) else {
        *pending = None;
        return refuse("That code has expired. In zWork, open Settings, then Computer access, and show a new one.");
    };
    if typed != p.code {
        p.tries += 1;
        if p.tries >= MAX_TRIES {
            *pending = None;
            return refuse("Too many wrong tries. In zWork, show a new code and type that one.");
        }
        return refuse("That code didn't match. Check the one zWork shows and try again.");
    }
    *pending = None;
    let key: String = (0..32).map(|_| format!("{:02x}", rand::thread_rng().gen::<u8>())).collect();
    if let Err(e) = write_key(&key) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Couldn't save the pairing: {e}") })));
    }
    (StatusCode::OK, Json(json!({ "key": key })))
}

fn write_key(key: &str) -> std::io::Result<()> {
    let path = key_path();
    std::fs::write(&path, key)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn code_trades_for_a_key_once() {
        let _g = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("zwork-pair-{}", std::process::id()));
        std::env::set_var("ZWORK_HOME", &dir);
        let _ = pair_code().await;
        let code = PENDING.lock().unwrap().as_ref().unwrap().code.clone();

        let wrong = pair(Json(PairBody { code: "x".into() })).await.into_response();
        assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
        assert!(!key_ok(None) && paired_key().is_none());

        let ok = pair(Json(PairBody { code: format!("{} {}", &code[..3], &code[3..]) })).await.into_response();
        assert_eq!(ok.status(), StatusCode::OK);
        let key = paired_key().unwrap();
        assert!(key_ok(Some(&key)) && !key_ok(Some("nope")));

        // The code is spent.
        let again = pair(Json(PairBody { code })).await.into_response();
        assert_eq!(again.status(), StatusCode::BAD_REQUEST);

        std::env::remove_var("ZWORK_HOME");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn panel_routes_are_chat_only() {
        assert!(panel_route("/api/chat/stream") && panel_route("/api/chats/abc/stop") && panel_route("/api/providers"));
        assert!(!panel_route("/api/chats") && !panel_route("/api/run-python") && !panel_route("/api/settings") && !panel_route("/api/providers/catalog"));
    }

    #[test]
    fn the_copy_follows_the_app_after_an_update() {
        let base = std::env::temp_dir().join(format!("zwork-ext-{}", uuid::Uuid::new_v4().simple()));
        let (app, copy) = (base.join("app"), base.join("copy"));
        std::fs::create_dir_all(app.join("icons")).unwrap();
        std::fs::write(app.join("manifest.json"), r#"{"version":"0.8.1"}"#).unwrap();
        std::fs::write(app.join("old.js"), "old").unwrap();
        std::fs::write(app.join("icons/16.png"), "png").unwrap();
        sync_dir(&app, &copy).unwrap();
        assert_eq!(std::fs::read_to_string(copy.join("manifest.json")).unwrap(), r#"{"version":"0.8.1"}"#);

        // The app updates: a changed file, a new one, a removed one.
        std::fs::write(app.join("manifest.json"), r#"{"version":"0.8.2"}"#).unwrap();
        std::fs::write(app.join("new.js"), "new").unwrap();
        std::fs::remove_file(app.join("old.js")).unwrap();
        sync_dir(&app, &copy).unwrap();
        assert_eq!(std::fs::read_to_string(copy.join("manifest.json")).unwrap(), r#"{"version":"0.8.2"}"#);
        assert!(copy.join("new.js").exists() && !copy.join("old.js").exists());
        assert!(copy.join("icons/16.png").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn no_bundle_means_no_folder_and_a_failed_copy_hands_out_the_bundle() {
        let base = std::env::temp_dir().join(format!("zwork-ext-{}", uuid::Uuid::new_v4().simple()));
        let app = base.join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("manifest.json"), "{}").unwrap();
        assert_eq!(refresh_into(None, &base.join("copy")), None);

        // The copy's parent is a file, so it can't be made: the app's own folder is used.
        std::fs::write(base.join("blocker"), "x").unwrap();
        assert_eq!(refresh_into(Some(app.clone()), &base.join("blocker").join("copy")), Some(app.clone()));
        assert_eq!(refresh_into(Some(app.clone()), &base.join("copy")), Some(base.join("copy")));
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_in_the_bundle_are_not_followed() {
        let base = std::env::temp_dir().join(format!("zwork-ext-{}", uuid::Uuid::new_v4().simple()));
        let (app, copy) = (base.join("app"), base.join("copy"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("manifest.json"), "{}").unwrap();
        std::fs::write(base.join("secret.txt"), "private").unwrap();
        std::os::unix::fs::symlink(base.join("secret.txt"), app.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&base, app.join("up")).unwrap();
        sync_dir(&app, &copy).unwrap();
        assert!(copy.join("manifest.json").exists());
        assert!(!copy.join("link.txt").exists() && !copy.join("up").exists());
        // No temp file is left behind either.
        assert_eq!(std::fs::read_dir(&copy).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(base);
    }
}
