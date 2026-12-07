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
    Json(json!({ "code": code, "expires_in": CODE_TTL.as_secs(), "extension_dir": extension_dir() }))
}

/// The extension folder the app ships, so Settings can show it in Finder or
/// Explorer for the user to drag into chrome://extensions.
/// shortcut: until it's on the Chrome Web Store, installing means loading this folder by hand.
fn extension_dir() -> Option<PathBuf> {
    let exe_resources = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.join("Resources")));
    [std::env::var_os("ZWORK_RESOURCES").map(PathBuf::from), exe_resources]
        .into_iter()
        .flatten()
        .map(|r| r.join("extension"))
        .chain([crate::paths::repo_root().join("app/src-tauri/extension")])
        .find(|d| d.join("manifest.json").exists())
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
}
