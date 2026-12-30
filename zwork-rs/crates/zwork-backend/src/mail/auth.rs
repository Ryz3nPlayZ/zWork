//! Google sign-in for the on-device mail cache.
//!
//! The installed-app OAuth flow: zWork opens Google's consent page in the
//! browser with a PKCE challenge, Google redirects to a one-shot listener on
//! `127.0.0.1`, and the code is exchanged for a refresh token that stays in
//! `secrets.json` on this device. Only `gmail.readonly` is asked for: the
//! cache never sends, and sending stays with the approve-before-send flow.
//!
//! The OAuth client comes from zWork's own Google Cloud project, not
//! Composio. Until that exists the client id is read at runtime (see
//! `client_config`), so nothing here is hard-coded.

use crate::http_body::{self, CappedBody};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const SCOPE: &str = "https://www.googleapis.com/auth/gmail.readonly";
pub(super) const REFRESH_TOKEN_KEY: &str = "google_mail_refresh_token";
/// How long the browser sign-in may take before the listener gives up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(300);

fn auth_url_base() -> String {
    std::env::var("ZWORK_GOOGLE_AUTH_URL").unwrap_or_else(|_| "https://accounts.google.com/o/oauth2/v2/auth".into())
}

fn token_url() -> String {
    std::env::var("ZWORK_GOOGLE_TOKEN_URL").unwrap_or_else(|_| "https://oauth2.googleapis.com/token".into())
}

fn revoke_url() -> String {
    std::env::var("ZWORK_GOOGLE_REVOKE_URL").unwrap_or_else(|_| "https://oauth2.googleapis.com/revoke".into())
}

// ─── OAuth client ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct ClientConfig {
    pub client_id: String,
    /// Google issues a secret even to desktop clients and wants it on the
    /// token call; for an installed app it is not confidential.
    pub client_secret: String,
}

/// Where the OAuth client comes from, first match wins:
/// 1. `ZWORK_GOOGLE_CLIENT_ID` (+ `ZWORK_GOOGLE_CLIENT_SECRET`) in the environment;
/// 2. `google-oauth-client.json` in `ZWORK_HOME` (the file Google Cloud
///    downloads for a Desktop client);
/// 3. the same two variables baked in at build time.
pub fn client_config() -> Option<ClientConfig> {
    if let Ok(id) = std::env::var("ZWORK_GOOGLE_CLIENT_ID") {
        if !id.trim().is_empty() {
            return Some(ClientConfig {
                client_id: id.trim().to_string(),
                client_secret: std::env::var("ZWORK_GOOGLE_CLIENT_SECRET").unwrap_or_default().trim().to_string(),
            });
        }
    }
    let file = crate::paths::home_dir().join("google-oauth-client.json");
    if let Some(cfg) = std::fs::read_to_string(&file).ok().and_then(|s| parse_client_file(&s)) {
        return Some(cfg);
    }
    match option_env!("ZWORK_GOOGLE_CLIENT_ID") {
        Some(id) if !id.trim().is_empty() => Some(ClientConfig {
            client_id: id.trim().to_string(),
            client_secret: option_env!("ZWORK_GOOGLE_CLIENT_SECRET").unwrap_or("").trim().to_string(),
        }),
        _ => None,
    }
}

/// Google's download is `{"installed": {"client_id": …, "client_secret": …}}`;
/// a flat `{"client_id": …}` is accepted too.
pub fn parse_client_file(text: &str) -> Option<ClientConfig> {
    let v: Value = serde_json::from_str(text).ok()?;
    let inner = v.get("installed").or_else(|| v.get("web")).unwrap_or(&v);
    let id = inner["client_id"].as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    Some(ClientConfig {
        client_id: id.to_string(),
        client_secret: inner["client_secret"].as_str().unwrap_or("").trim().to_string(),
    })
}

// ─── Account record ──────────────────────────────────────────────────────────

/// What the app remembers about the connected mailbox, beside the token.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Account {
    pub email: String,
    pub connected_at: i64,
    /// Set by "Clear cache": syncing waits until the user asks again.
    #[serde(default)]
    pub paused: bool,
    /// Google refused the refresh token (testing-mode clients expire them
    /// after 7 days): the user has to sign in again.
    #[serde(default)]
    pub needs_reauth: bool,
}

fn account_path() -> std::path::PathBuf {
    let dir = crate::paths::home_dir().join("mail");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("account.json")
}

pub fn account() -> Option<Account> {
    if refresh_token().is_none() {
        return None;
    }
    let text = std::fs::read_to_string(account_path()).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_account(a: &Account) {
    if let Ok(text) = serde_json::to_string_pretty(a) {
        if let Err(e) = crate::paths::replace_file(&account_path(), text.as_bytes()) {
            tracing::warn!("could not save the mail account: {e}");
        }
    }
}

pub fn update_account(f: impl FnOnce(&mut Account)) {
    if let Some(mut a) = account() {
        f(&mut a);
        save_account(&a);
    }
}

fn refresh_token() -> Option<String> {
    let t = crate::secretstore::get_api_key(REFRESH_TOKEN_KEY);
    if t.is_empty() { None } else { Some(t) }
}

/// Forget the sign-in on this device, and ask Google to revoke it.
pub async fn disconnect() {
    if let Some(token) = refresh_token() {
        let _ = http().post(revoke_url()).form(&[("token", token.as_str())]).send().await;
    }
    crate::secretstore::set_api_key(REFRESH_TOKEN_KEY, "");
    let _ = std::fs::remove_file(account_path());
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ─── Access tokens ───────────────────────────────────────────────────────────

static ACCESS: Mutex<Option<(String, Instant)>> = Mutex::new(None);

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(30)).build().unwrap_or_default()
}

#[derive(Debug)]
pub enum TokenError {
    NotConnected,
    /// Google refused the refresh token: sign in again.
    Expired,
    Other(String),
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TokenError::NotConnected => write!(f, "Gmail isn't connected on this device"),
            TokenError::Expired => write!(f, "Google asked you to sign in again"),
            TokenError::Other(e) => write!(f, "{e}"),
        }
    }
}

/// A live access token, refreshed when it is within a minute of expiring.
pub async fn access_token() -> Result<String, TokenError> {
    if let Some((token, expires)) = ACCESS.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        if Instant::now() + Duration::from_secs(60) < expires {
            return Ok(token);
        }
    }
    let refresh = refresh_token().ok_or(TokenError::NotConnected)?;
    let cfg = client_config().ok_or_else(|| TokenError::Other("No Google OAuth client is set up for mail".into()))?;
    let res = http()
        .post(token_url())
        .form(&[
            ("client_id", cfg.client_id.as_str()),
            ("client_secret", cfg.client_secret.as_str()),
            ("refresh_token", refresh.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|e| TokenError::Other(e.to_string()))?;
    let status = res.status();
    let body: Value = res.json_capped(http_body::SMALL).await.unwrap_or(Value::Null);
    if !status.is_success() {
        if body["error"].as_str() == Some("invalid_grant") {
            update_account(|a| a.needs_reauth = true);
            return Err(TokenError::Expired);
        }
        return Err(TokenError::Other(format!("Google token refresh failed ({status})")));
    }
    let token = body["access_token"].as_str().unwrap_or("").to_string();
    if token.is_empty() {
        return Err(TokenError::Other("Google sent no access token".into()));
    }
    let ttl = body["expires_in"].as_u64().unwrap_or(3600);
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = Some((token.clone(), Instant::now() + Duration::from_secs(ttl)));
    Ok(token)
}

/// Drop the cached access token after Gmail refused it.
pub fn forget_access_token() {
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ─── Browser sign-in ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnectState {
    #[default]
    Idle,
    Waiting,
    Done { email: String },
    Failed { error: String },
}

static CONNECT: Mutex<ConnectState> = Mutex::new(ConnectState::Idle);

pub fn connect_state() -> ConnectState {
    CONNECT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_connect_state(s: ConnectState) {
    *CONNECT.lock().unwrap_or_else(|e| e.into_inner()) = s;
}

fn random_token(bytes: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf)
}

pub fn pkce_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Open a listener and return the Google consent URL for the app to open in
/// the browser. The sign-in finishes in the background; poll `connect_state`.
pub async fn start_connect() -> Result<String, String> {
    let cfg = client_config().ok_or_else(|| {
        "Gmail can't be connected in this version of zWork yet. Connect Gmail in Settings, under Connected apps, instead.".to_string()
    })?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}");
    let verifier = random_token(48);
    let state = random_token(24);
    let url = reqwest::Url::parse_with_params(
        &auth_url_base(),
        &[
            ("client_id", cfg.client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("code_challenge", pkce_challenge(&verifier).as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ],
    )
    .map_err(|e| e.to_string())?
    .to_string();
    set_connect_state(ConnectState::Waiting);
    tracing::info!("mail: Google sign-in started (loopback port {port})");
    tokio::spawn(async move {
        let outcome = tokio::time::timeout(CONNECT_TIMEOUT, finish_connect(listener, cfg, redirect_uri, verifier, state)).await;
        match outcome {
            Ok(Ok(email)) => {
                tracing::info!("mail: Google sign-in finished; first sync starting");
                set_connect_state(ConnectState::Done { email });
                tokio::spawn(super::sync::sync_now());
            }
            Ok(Err(error)) => {
                tracing::info!("mail: Google sign-in failed: {error}");
                set_connect_state(ConnectState::Failed { error })
            }
            Err(_) => {
                tracing::info!("mail: Google sign-in timed out");
                set_connect_state(ConnectState::Failed { error: "The Google sign-in timed out. Try again.".into() })
            }
        }
    });
    Ok(url)
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>zWork</title>\
<body style=\"font-family:system-ui;padding:48px;text-align:center\">\
<h2>You're signed in</h2><p>You can close this tab and go back to zWork.</p></body>";

fn failed_page(reason: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><title>zWork</title>\
         <body style=\"font-family:system-ui;padding:48px;text-align:center\">\
         <h2>Sign-in didn't finish</h2><p>{}</p><p>Go back to zWork and try again.</p></body>",
        reason.replace('<', "&lt;")
    )
}

async fn respond(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    use tokio::io::AsyncWriteExt;
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The request line's path, e.g. `/?code=…&state=…`.
async fn read_request_path(stream: &mut tokio::net::TcpStream) -> Option<String> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&buf);
    let line = text.lines().next()?;
    let mut parts = line.split_whitespace();
    (parts.next()? == "GET").then_some(())?;
    parts.next().map(str::to_string)
}

async fn finish_connect(
    listener: tokio::net::TcpListener,
    cfg: ClientConfig,
    redirect_uri: String,
    verifier: String,
    state: String,
) -> Result<String, String> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let Some(path) = read_request_path(&mut stream).await else { continue };
        let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1{path}")) else { continue };
        let query: std::collections::HashMap<String, String> = url.query_pairs().into_owned().collect();
        if let Some(err) = query.get("error") {
            // Google's error is a short code such as `access_denied`; keep only that.
            let code: String = err.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect();
            let reason = if code == "access_denied" {
                "You didn't allow access.".to_string()
            } else {
                format!("Google returned an error ({code}).")
            };
            respond(&mut stream, "200 OK", &failed_page(&reason)).await;
            return Err(reason);
        }
        let Some(code) = query.get("code") else {
            // The browser asking for /favicon.ico and the like.
            respond(&mut stream, "404 Not Found", "").await;
            continue;
        };
        if query.get("state") != Some(&state) {
            respond(&mut stream, "400 Bad Request", &failed_page("The sign-in link didn't match.")).await;
            return Err("The sign-in reply didn't match this request.".into());
        }
        if !query.get("scope").map(|s| s.split(' ').any(|x| x == SCOPE)).unwrap_or(true) {
            respond(&mut stream, "200 OK", &failed_page("zWork needs permission to read your mail.")).await;
            return Err("Read access to Gmail wasn't granted.".into());
        }
        match exchange_code(&cfg, code, &redirect_uri, &verifier).await {
            Ok(email) => {
                respond(&mut stream, "200 OK", DONE_PAGE).await;
                return Ok(email);
            }
            Err(e) => {
                respond(&mut stream, "200 OK", &failed_page("zWork couldn't finish signing in.")).await;
                return Err(e);
            }
        }
    }
}

async fn exchange_code(cfg: &ClientConfig, code: &str, redirect_uri: &str, verifier: &str) -> Result<String, String> {
    let res = http()
        .post(token_url())
        .form(&[
            ("code", code),
            ("client_id", cfg.client_id.as_str()),
            ("client_secret", cfg.client_secret.as_str()),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code"),
            ("code_verifier", verifier),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    let body: Value = res.json_capped(http_body::SMALL).await.unwrap_or(Value::Null);
    if !status.is_success() {
        // `invalid_client` here almost always means the client secret is
        // missing or wrong; the code is safe to show and to log.
        let code: String = body["error"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect();
        return Err(if code.is_empty() {
            format!("Google refused the sign-in ({status}).")
        } else {
            format!("Google refused the sign-in ({status}, {code}).")
        });
    }
    let refresh = body["refresh_token"].as_str().unwrap_or("");
    let access = body["access_token"].as_str().unwrap_or("");
    if refresh.is_empty() || access.is_empty() {
        return Err("Google didn't return a lasting sign-in. Remove zWork from your Google account's third-party access and try again.".into());
    }
    let ttl = body["expires_in"].as_u64().unwrap_or(3600);
    let profile = super::gmail::profile(access).await.map_err(|e| e.to_string())?;
    // A different mailbox than before: start the cache over.
    if let Ok(text) = std::fs::read_to_string(account_path()) {
        if let Ok(prev) = serde_json::from_str::<Account>(&text) {
            if !prev.email.eq_ignore_ascii_case(&profile.email) {
                let _ = super::store::clear();
            }
        }
    }
    crate::secretstore::set_api_key(REFRESH_TOKEN_KEY, refresh);
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = Some((access.to_string(), Instant::now() + Duration::from_secs(ttl)));
    save_account(&Account {
        email: profile.email.clone(),
        connected_at: chrono::Utc::now().timestamp_millis(),
        paused: false,
        needs_reauth: false,
    });
    Ok(profile.email)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_googles_client_file() {
        let cfg = parse_client_file(r#"{"installed":{"client_id":"123.apps.googleusercontent.com","client_secret":"GOCSPX-x","redirect_uris":["http://localhost"]}}"#).unwrap();
        assert_eq!(cfg.client_id, "123.apps.googleusercontent.com");
        assert_eq!(cfg.client_secret, "GOCSPX-x");
        assert_eq!(parse_client_file(r#"{"client_id":"abc"}"#).unwrap().client_secret, "");
        assert!(parse_client_file(r#"{"installed":{"client_id":""}}"#).is_none());
        assert!(parse_client_file("not json").is_none());
    }

    #[test]
    fn pkce_matches_the_rfc_example() {
        // RFC 7636 appendix B.
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_ne!(random_token(32), random_token(32));
    }
}
