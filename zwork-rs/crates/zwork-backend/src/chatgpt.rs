//! "Sign in with ChatGPT": run zWork's own agent on the user's ChatGPT plan.
//!
//! Only the sign-in, the tokens and the request limits live here; the agent
//! loop and the Responses adapter are the same ones API keys use. zWork's
//! servers never see these turns, so they can't count against its allowance.
//!
//! Switched off until OpenAI confirms zWork may offer it (it sells a paid
//! plan): docs/research/subscription-signin-terms.md.

use crate::http_body::{self, CappedBody};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use axum::{Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Flip once OpenAI confirms eligibility. `ZWORK_CHATGPT_PLAN=1` for testing.
const SHIPPED: bool = false;

pub const PROVIDER: &str = "chatgpt_plan";
pub const MODEL_PREFIX: &str = "chatgpt:";
pub const API_BASE: &str = "https://api.openai.com/v1";
/// Stands in for the API key inside the agent loop; the adapter swaps in a
/// fresh token per request, so the real one never travels with a run.
pub const KEY_PLACEHOLDER: &str = "chatgpt-plan";

const ISSUER: &str = "https://auth.openai.com";
const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
const DISCOVERY_URL: &str = "https://auth.openai.com/.well-known/openid-configuration";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(600);
/// Refresh tokens that stop working for good: sign in again.
const DEAD_REFRESH: [&str; 6] = [
    "invalid_grant",
    "invalid_refresh_token",
    "token_expired",
    "refresh_token_expired",
    "refresh_token_invalidated",
    "refresh_token_reused",
];

pub fn available() -> bool {
    SHIPPED || std::env::var("ZWORK_CHATGPT_PLAN").is_ok_and(|v| v == "1")
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct PlanModel {
    pub slug: String,
    pub name: String,
}

/// `chatgpt.json` (0600) in the state directory. Like `secrets.json`, a file
/// on purpose: see secretstore.rs.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Store {
    host_id: String,
    client_id: String,
    subject: String,
    email: String,
    access_token: String,
    refresh_token: String,
    expires_at: u64,
    scope: String,
    models: Vec<PlanModel>,
}

impl Store {
    fn signed_in(&self) -> bool {
        !self.refresh_token.is_empty()
    }
    fn plan_allowed(&self) -> bool {
        self.scope.split_whitespace().any(|s| s == PLAN_SCOPE)
    }
    /// Forget the session; keep the registration so reconnecting reuses it.
    fn clear_tokens(&mut self) {
        self.access_token.clear();
        self.refresh_token.clear();
        self.scope.clear();
        self.expires_at = 0;
        self.email.clear();
        self.models.clear();
    }
}

fn store_path() -> std::path::PathBuf {
    crate::paths::home_dir().join("chatgpt.json")
}

fn load() -> Store {
    fs::read_to_string(store_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(store: &Store) -> Result<(), String> {
    let path = store_path();
    let tmp = path.with_extension("json.tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let body = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    opts.open(&tmp)
        .and_then(|mut f| f.write_all(&body))
        .and_then(|_| fs::rename(&tmp, &path))
        .map_err(|e| format!("Couldn't save the ChatGPT sign-in: {e}"))
}

/// Signed in, with permission to use the plan.
pub fn connected() -> bool {
    if !available() {
        return false;
    }
    let s = load();
    s.signed_in() && s.plan_allowed()
}

/// Models the picker should offer.
pub fn models() -> Vec<PlanModel> {
    if connected() {
        load().models
    } else {
        Vec::new()
    }
}

// ---------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------

/// One writer at a time: refresh tokens rotate, so two refreshes at once
/// would sign the user out.
static WRITER: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_default()
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    id_token: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    scope: String,
}

impl Tokens {
    fn apply(&self, s: &mut Store) {
        s.access_token = self.access_token.clone();
        if !self.refresh_token.is_empty() {
            s.refresh_token = self.refresh_token.clone();
        }
        if !self.scope.is_empty() {
            s.scope = self.scope.clone();
        }
        s.expires_at = now()
            + if self.expires_in == 0 {
                3600
            } else {
                self.expires_in
            };
    }
}

/// `Err` carries the OAuth error code (never the response body: it may echo
/// tokens), or a network error.
async fn token_request(form: &[(&str, &str)]) -> Result<Tokens, String> {
    let res = http()
        .post(TOKEN_URL)
        .form(form)
        .send()
        .await
        .map_err(|e| format!("network error: {e}"))?;
    let status = res.status();
    let body: Value = res.json_capped(http_body::SMALL).await.unwrap_or(Value::Null);
    if !status.is_success() {
        let code = body["error"]
            .as_str()
            .or_else(|| body["error"]["code"].as_str())
            .unwrap_or("unknown_error");
        return Err(format!("{} {code}", status.as_u16()));
    }
    serde_json::from_value(body).map_err(|_| "unexpected token response".to_string())
}

/// A usable access token, refreshed when it's about to expire. Errors start
/// with a `chatgpt_plan_*` code the error mapper and retry classifier know.
pub async fn access_token() -> Result<String, String> {
    const SIGNED_OUT: &str = "chatgpt_plan_signed_out: reconnect your ChatGPT plan";
    let _writer = WRITER.lock().await;
    let mut s = load();
    if !available() || !s.signed_in() || !s.plan_allowed() {
        return Err(SIGNED_OUT.into());
    }
    if s.expires_at > now() + 60 {
        return Ok(s.access_token);
    }
    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", s.client_id.as_str()),
        ("refresh_token", s.refresh_token.as_str()),
        ("resource", API_BASE),
    ];
    match token_request(&form).await {
        Ok(tokens) => {
            tokens.apply(&mut s);
            save(&s)?;
            Ok(s.access_token)
        }
        Err(e) if DEAD_REFRESH.iter().any(|code| e.ends_with(code)) => {
            s.clear_tokens();
            save(&s)?;
            Err(SIGNED_OUT.into())
        }
        Err(e) => Err(format!(
            "ChatGPT sign-in refresh failed, try your request again ({e})"
        )),
    }
}

/// Fit a Responses request to what plan usage accepts: no output caps or
/// sampling knobs, and tools travel as an `additional_tools` input item.
pub fn adapt_request(body: &mut Value) {
    let Some(p) = body.as_object_mut() else {
        return;
    };
    for field in [
        "background",
        "conversation",
        "max_output_tokens",
        "max_tool_calls",
        "metadata",
        "moderation",
        "multi_agent",
        "previous_response_id",
        "prompt",
        "prompt_cache_retention",
        "safety_identifier",
        "temperature",
        "top_logprobs",
        "top_p",
        "truncation",
        "user",
    ] {
        p.remove(field);
    }
    if let Some(tools) = p.remove("tools") {
        if let Some(input) = p.get_mut("input").and_then(Value::as_array_mut) {
            input.insert(
                0,
                json!({"type": "additional_tools", "role": "developer", "tools": tools}),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Models
// ---------------------------------------------------------------------------

/// The account's own list, in OpenAI's order.
fn parse_models(body: &Value) -> Vec<PlanModel> {
    body["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let slug = m["slug"].as_str()?;
            let name = m["display_name"].as_str().unwrap_or(slug);
            Some(PlanModel {
                slug: slug.to_string(),
                name: name.to_string(),
            })
        })
        .collect()
}

async fn refresh_models() -> Result<(), String> {
    let token = access_token().await?;
    let body: Value = http()
        .get(format!("{API_BASE}/models"))
        .bearer_auth(token)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Couldn't read your ChatGPT models: {e}"))?
        .json_capped(http_body::API)
        .await
        .map_err(|e| e.to_string())?;
    let _writer = WRITER.lock().await;
    let mut s = load();
    if s.signed_in() {
        s.models = parse_models(&body);
        save(&s)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Sign in (PKCE with a loopback callback)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Attempt {
    /// Bumped per attempt, so a stale one can't report over a newer one.
    id: u64,
    waiting: bool,
    error: Option<String>,
}

static ATTEMPT: LazyLock<Mutex<Attempt>> = LazyLock::new(Default::default);

fn attempt() -> std::sync::MutexGuard<'static, Attempt> {
    ATTEMPT.lock().unwrap_or_else(|e| e.into_inner())
}

fn finish_attempt(id: u64, error: Option<String>) {
    let mut a = attempt();
    if a.id == id {
        a.waiting = false;
        a.error = error;
    }
}

struct Flow {
    id: u64,
    state: String,
    nonce: String,
    verifier: String,
    redirect_uri: String,
    /// Empty on first registration.
    client_id: String,
    done: tokio::sync::Notify,
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn authorize_url(store: &Store, flow: &Flow) -> Result<String, String> {
    let mut url = reqwest::Url::parse(AUTHORIZE_URL).map_err(|e| e.to_string())?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(flow.verifier.as_bytes()));
    {
        let mut q = url.query_pairs_mut();
        if store.client_id.is_empty() {
            q.append_pair("client_id", "dynamic_agent_client")
                .append_pair("agent_name_hint", "zWork");
        } else {
            q.append_pair("client_id", &store.client_id);
        }
        q.append_pair("ext_agent_host_id", &store.host_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &flow.redirect_uri)
            .append_pair("scope", SCOPES)
            .append_pair("resource", API_BASE)
            .append_pair("state", &flow.state)
            .append_pair("nonce", &flow.nonce)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge);
        // Signed in but the plan permission was declined: ask again.
        if store.signed_in() && !store.plan_allowed() {
            q.append_pair("prompt", "consent");
        }
    }
    Ok(url.into())
}

/// Start a sign-in and return the page to open in the user's browser.
async fn start_sign_in() -> Result<String, String> {
    let store = {
        let _writer = WRITER.lock().await;
        let mut s = load();
        if s.host_id.is_empty() {
            s.host_id = format!("urn:uuid:{}", uuid::Uuid::new_v4());
            save(&s)?;
        }
        s
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Couldn't start the sign-in: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let id = {
        let mut a = attempt();
        a.id += 1;
        a.waiting = true;
        a.error = None;
        a.id
    };
    let flow = Arc::new(Flow {
        id,
        state: random_token(),
        nonce: random_token(),
        verifier: random_token(),
        redirect_uri: format!("http://127.0.0.1:{port}/auth/callback"),
        client_id: store.client_id.clone(),
        done: Default::default(),
    });
    let url = authorize_url(&store, &flow)?;
    let app = Router::new()
        .route("/auth/callback", get(callback))
        .with_state(flow.clone());
    tokio::spawn(async move {
        let shutdown = async move {
            if tokio::time::timeout(SIGN_IN_TIMEOUT, flow.done.notified())
                .await
                .is_err()
            {
                finish_attempt(
                    flow.id,
                    Some("The sign-in took too long. Try again.".into()),
                );
            }
        };
        if let Err(e) = axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await
        {
            finish_attempt(id, Some(format!("Couldn't finish the sign-in: {e}")));
        }
    });
    Ok(url)
}

fn page(status: StatusCode, message: &str) -> (StatusCode, Html<String>) {
    // `message` is always one of our own strings, never callback input.
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>zWork</title>\
         <body style=\"font:16px system-ui;margin:15vh auto;max-width:28rem;text-align:center\"><p>{message}</p>"
    );
    (status, Html(html))
}

async fn callback(
    State(flow): State<Arc<Flow>>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    // Anything without our state is not this sign-in; keep waiting.
    if q.get("state") != Some(&flow.state) {
        return page(
            StatusCode::BAD_REQUEST,
            "This sign-in link isn't current. Start again from zWork.",
        );
    }
    let result = complete_sign_in(&flow, &q).await;
    finish_attempt(flow.id, result.as_ref().err().cloned());
    flow.done.notify_one();
    match result {
        Ok(()) => page(
            StatusCode::OK,
            "You're signed in. You can close this tab and go back to zWork.",
        ),
        Err(_) => page(
            StatusCode::OK,
            "That didn't work. Go back to zWork to see why and try again.",
        ),
    }
}

async fn complete_sign_in(flow: &Flow, q: &HashMap<String, String>) -> Result<(), String> {
    if let Some(error) = q.get("error") {
        return Err(if error == "access_denied" {
            "You cancelled the sign-in.".into()
        } else {
            "ChatGPT didn't complete the sign-in. Try again.".into()
        });
    }
    let code = q
        .get("code")
        .ok_or("ChatGPT didn't send a sign-in code. Try again.")?;
    let issued = q.get("client_id").map(String::as_str).unwrap_or("");
    let client_id = match (flow.client_id.as_str(), issued) {
        ("", "") => return Err("ChatGPT didn't finish registering zWork. Try again.".into()),
        ("", issued) => issued,
        (saved, "") => saved,
        (saved, issued) if saved == issued => saved,
        _ => return Err("ChatGPT answered for a different app. Try again.".into()),
    }
    .to_string();
    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id.as_str()),
        ("code", code.as_str()),
        ("code_verifier", flow.verifier.as_str()),
        ("redirect_uri", flow.redirect_uri.as_str()),
        ("resource", API_BASE),
    ];
    let tokens = token_request(&form)
        .await
        .map_err(|e| format!("ChatGPT refused the sign-in ({e}). Try again."))?;
    let claims = verify_id_token(&tokens.id_token, &client_id, &flow.nonce).await?;
    {
        let _writer = WRITER.lock().await;
        if attempt().id != flow.id {
            return Err("A newer sign-in replaced this one.".into());
        }
        let mut s = load();
        if !s.subject.is_empty() && s.subject != claims.sub {
            // The saved registration belongs to the other account.
            s.clear_tokens();
            s.client_id.clear();
            s.subject.clear();
            save(&s)?;
            return Err("That's a different ChatGPT account. Connect again to use it.".into());
        }
        s.client_id = client_id;
        s.subject = claims.sub;
        s.email = claims.email;
        s.scope.clear();
        tokens.apply(&mut s);
        save(&s)?;
    }
    if connected() {
        // The picker fills in from `status` if this fails.
        let _ = refresh_models().await;
    }
    Ok(())
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    nonce: String,
}

async fn verify_id_token(id_token: &str, client_id: &str, nonce: &str) -> Result<Claims, String> {
    use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
    const BAD: &str = "Couldn't verify who signed in. Try again.";
    let fetch = |url: String| async move {
        http()
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|_| BAD.to_string())
    };
    let discovery: Value = fetch(DISCOVERY_URL.into())
        .await?
        .json_capped(http_body::SMALL)
        .await
        .map_err(|_| BAD)?;
    let jwks_uri = discovery["jwks_uri"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .ok_or(BAD)?;
    let keys: JwkSet = fetch(jwks_uri.into())
        .await?
        .json_capped(http_body::SMALL)
        .await
        .map_err(|_| BAD)?;
    let header = decode_header(id_token).map_err(|_| BAD)?;
    let jwk = header
        .kid
        .as_deref()
        .and_then(|kid| keys.find(kid))
        .ok_or(BAD)?;
    let key = DecodingKey::from_jwk(jwk).map_err(|_| BAD)?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[ISSUER]);
    validation.set_audience(&[client_id]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    let claims = decode::<Claims>(id_token, &key, &validation)
        .map_err(|_| BAD)?
        .claims;
    if claims.nonce != nonce {
        return Err(BAD.into());
    }
    Ok(claims)
}

async fn sign_out() -> Result<(), String> {
    // Cancel any sign-in still waiting.
    {
        let mut a = attempt();
        a.id += 1;
        a.waiting = false;
        a.error = None;
    }
    let _writer = WRITER.lock().await;
    let mut s = load();
    if s.signed_in() {
        // Best effort: forgetting the tokens locally is what matters.
        if let Ok(res) = http().get(DISCOVERY_URL).send().await {
            let discovery: Value = res.json_capped(http_body::SMALL).await.unwrap_or(Value::Null);
            if let Some(url) = discovery["revocation_endpoint"]
                .as_str()
                .filter(|u| u.starts_with("https://"))
            {
                let form = [
                    ("token", s.refresh_token.as_str()),
                    ("token_type_hint", "refresh_token"),
                    ("client_id", s.client_id.as_str()),
                ];
                let _ = http().post(url).form(&form).send().await;
            }
        }
    }
    s.clear_tokens();
    save(&s)
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

pub async fn get_status() -> Json<Value> {
    if !available() {
        return Json(json!({ "available": false }));
    }
    let waiting = attempt().waiting;
    if !waiting && connected() && load().models.is_empty() {
        let _ = refresh_models().await;
    }
    let s = load();
    let error = attempt().error.clone();
    let state = if waiting {
        "signing_in"
    } else if !s.signed_in() {
        "signed_out"
    } else if !s.plan_allowed() {
        "plan_off"
    } else {
        "connected"
    };
    Json(json!({
        "available": true,
        "state": state,
        "email": s.email,
        "error": error,
        "models": s.models.len(),
    }))
}

pub async fn post_sign_in() -> impl IntoResponse {
    if !available() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Not available" })),
        );
    }
    match start_sign_in().await {
        Ok(url) => (StatusCode::OK, Json(json!({ "url": url }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        ),
    }
}

pub async fn post_sign_out() -> impl IntoResponse {
    match sign_out().await {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_requests_drop_unsupported_fields_and_move_tools_into_input() {
        let mut body = json!({
            "model": "gpt-x", "stream": true, "store": false, "temperature": 0.5,
            "max_output_tokens": 100, "prompt_cache_key": "c",
            "tools": [{"type": "function", "name": "read"}],
            "input": [{"role": "user", "content": "hi"}],
        });
        adapt_request(&mut body);
        for gone in ["temperature", "max_output_tokens", "tools"] {
            assert!(body.get(gone).is_none(), "{gone} still sent");
        }
        assert_eq!(body["prompt_cache_key"], "c");
        assert_eq!(body["input"][0]["type"], "additional_tools");
        assert_eq!(body["input"][0]["tools"][0]["name"], "read");
        assert_eq!(body["input"][1]["role"], "user");
    }

    #[test]
    fn only_listed_models_are_offered_in_order() {
        let body = json!({"models": [
            {"slug": "b", "display_name": "B", "visibility": "list"},
            {"slug": "hidden", "visibility": "hide"},
            {"slug": "a", "visibility": "list"},
        ]});
        let slugs: Vec<_> = parse_models(&body)
            .into_iter()
            .map(|m| (m.slug, m.name))
            .collect();
        assert_eq!(
            slugs,
            [
                ("b".to_string(), "B".to_string()),
                ("a".to_string(), "a".to_string())
            ]
        );
    }

    #[test]
    fn first_sign_in_registers_and_later_ones_reuse_the_client() {
        let flow = Flow {
            id: 1,
            state: "s".into(),
            nonce: "n".into(),
            verifier: "v".into(),
            redirect_uri: "http://127.0.0.1:5000/auth/callback".into(),
            client_id: String::new(),
            done: Default::default(),
        };
        let mut store = Store {
            host_id: "urn:uuid:h".into(),
            ..Default::default()
        };
        let first = authorize_url(&store, &flow).unwrap();
        assert!(
            first.contains("client_id=dynamic_agent_client")
                && first.contains("agent_name_hint=zWork")
        );
        assert!(first.contains("code_challenge_method=S256") && !first.contains("prompt=consent"));
        store.client_id = "app_123".into();
        store.refresh_token = "r".into();
        let again = authorize_url(&store, &flow).unwrap();
        assert!(again.contains("client_id=app_123") && !again.contains("agent_name_hint"));
        assert!(
            again.contains("prompt=consent"),
            "plan permission missing, so ask again"
        );
    }
}
