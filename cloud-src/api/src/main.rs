use axum::{
    body::Bytes,
    extract::{Json, Path, Query, Request, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, patch, post, put},
    Router,
};
use http_body::CappedBody;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use hmac::{Hmac, Mac};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use sqlx::{postgres::PgPoolOptions, PgPool, Row};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::net::TcpListener;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::GovernorLayer;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing::{error, info, warn};
use uuid::Uuid;

mod account;
mod admin_insights;
mod client_ip;
mod http_body;
mod log_reports;
mod error_reports;
mod rooms;

#[derive(Clone)]
struct AppState {
    posthog_client: Client,
    posthog_key: String,
    posthog_host: String,
    stripe_secret_key: String,
    stripe_webhook_secret: String,
    db: PgPool,
    http_client: Client,
    /// Never follows redirects. The Google callback forward has to hand Better
    /// Auth's 302 (and the session cookie on it) back to the browser; a client
    /// that follows it fetches the app page itself and serves it from the API
    /// host, where none of the page's scripts resolve.
    auth_forward_client: Client,
    auth_session_url: Url,
    auth_internal_base: Url,
    auth_public_base: String,
    google_client_id: String,
    google_client_secret: String,
    owner_emails: Vec<String>,
    features: AppFeatures,
    gateway: GatewayConfig,
    composio_api_key: String,
    admin_token_secret: String,
    admin_token_ttl_hours: i64,
    /// Public no-login chat demo (`/api/demo/chat`). Separate from the
    /// authenticated gateway so it can never be reached by a leaked token,
    /// and so its rate limits are independent. In-memory only.
    demo: DemoConfig,
}

/// Configuration + per-IP accounting for the public `/api/demo/chat` endpoint.
/// All state lives in memory — a container restart resets the daily counters,
/// which is acceptable for a free public demo.
#[derive(Clone)]
struct DemoConfig {
    enabled: bool,
    /// Hard per-IP message cap per UTC day.
    daily_requests_per_ip: i64,
    /// Per-IP (hashed) → (UTC day-of-year index, count). Pruned lazily on read.
    daily_counts: Arc<DailyCounter>,
    /// Max messages accepted in one request body.
    max_messages: usize,
    /// Max total content characters across all messages.
    max_total_chars: usize,
    /// Upstream output cap. 2048 used to silently truncate long demo answers
    /// mid-sentence (stop_reason=max_tokens) with no client-side indication;
    /// 8192 keeps full-length answers flowing while bounding demo spend.
    max_tokens: i64,
    /// zWork-flavored system prompt prepended upstream-side.
    system_prompt: String,
}

#[derive(Default)]
struct DailyCounter {
    /// key = sha256(ip)[0..16] hex, value = (day_index, count)
    map: dashmap::DashMap<String, (u32, i64)>,
}

impl DailyCounter {
    /// Returns the current count for `ip_key` on `today`, after pruning stale
    /// entries from prior days. Mutates state (resets the day bucket on rollover).
    fn count_for_today(&self, ip_key: &str, today: u32) -> i64 {
        let mut entry = self
            .map
            .entry(ip_key.to_string())
            .or_insert((today, 0));
        if entry.0 != today {
            *entry = (today, 0);
        }
        entry.1
    }

    fn increment(&self, ip_key: &str, today: u32) {
        let mut entry = self
            .map
            .entry(ip_key.to_string())
            .or_insert((today, 0));
        if entry.0 != today {
            *entry = (today, 1);
        } else {
            entry.1 += 1;
        }
    }

    /// Drop entries from prior days so the map can't grow without bound.
    fn prune(&self, today: u32) {
        self.map.retain(|_, (day, _)| *day == today);
    }
}

const COMPOSIO_BASE_URL: &str = "https://backend.composio.dev/api/v3";

#[derive(Clone)]
struct AppFeatures {
    hosted_gateway: bool,
    billing: bool,
    email_auth: bool,
    coupons: bool,
}

#[derive(Clone)]
struct GatewayConfig {
    router_label: String,
    providers: Vec<GatewayProvider>,
    bearer_token: String,
    max_concurrent_roots: i64,
    pro_max_concurrent_roots: i64,
    max_max_concurrent_roots: i64,
    dev_coupon_codes: Vec<String>,
    /// Weekly API spend per plan, in USD. Pro defaults to $6.50 a month of
    /// its $12 price; Max to $26 of its $50 (docs/ROUTER-COST-2026-11.md).
    pro_weekly_usd: f64,
    max_weekly_usd: f64,
    /// One weekly pool shared by all free users, split evenly across those
    /// active this week and clamped per user.
    free_pool_weekly_usd: f64,
    free_user_weekly_min_usd: f64,
    free_user_weekly_max_usd: f64,
    /// Share of the weekly budget one 5-hour window may use.
    five_hour_share: f64,
    /// Runs a free user may have escalated to the stronger model per 30 days
    /// (their cost stays outside the pool).
    free_escalations_30d: i64,
    /// Percent of paid Flash runs sent to an A/B model instead.
    router_ab_percent: u64,
    /// A run this many calls long moves to the stronger model (0 = never).
    escalate_after_calls: i64,
    /// A run the classifier escalated goes back to Flash after this many
    /// calls on the stronger model (0 = never).
    escalated_handback_calls: i64,
    /// Send runs with a new image to the Vision route (Gemini). Off: they
    /// stay on Flash, whose models read images too.
    vision_for_images: bool,
    /// Free-plan runs go to OpenRouter's free models, with paid Flash as
    /// failover. `ROUTER_FREE_MODELS=0` turns it off.
    free_models: bool,
    /// Free-route calls a user gets per UTC day before their runs go to
    /// Flash (`ROUTER_FREE_PER_USER_DAILY`), so one user can't drain the
    /// account's shared free limit.
    free_per_user_daily: i64,
    /// The free models, in try order (`ROUTER_FREE_MODEL_LIST`, comma
    /// separated; default `FREE_MODELS`).
    free_model_list: Vec<String>,
    /// NVIDIA's API (build.nvidia.com), used only by the team models (see
    /// `TEAM_MODELS`). Empty (the default): the team models are off.
    nvidia_api_key: String,
    nvidia_base_url: String,
    /// How far past the budget a run already under way may go.
    continuation_headroom: f64,
    /// Dollars per usage unit shown in the app (≈ one typical Flash message).
    usage_unit_usd: f64,
}

#[derive(Clone)]
struct GatewayProvider {
    name: String,
    base_url: String,
    api_key: String,
    primary_model: String,
    fallback_model: String,
    protocol: GatewayProtocol,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GatewayProtocol {
    OpenAi,
    Anthropic,
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_f64(key: &str, default: f64) -> f64 {
    std::env::var(key).ok().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(default)
}

fn env_bool(key: &str, default: bool) -> bool {
    match std::env::var(key) {
        Ok(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

fn validate_internal_service_url(url: &Url, key: &str) {
    if !matches!(url.scheme(), "http" | "https") {
        panic!("{key} must use http or https");
    }
    if url.host_str().is_none() {
        panic!("{key} must include a host");
    }
    if !url.username().is_empty() || url.password().is_some() {
        panic!("{key} must not include URL credentials");
    }
    if url.query().is_some() || url.fragment().is_some() {
        panic!("{key} must not include query params or fragments");
    }
}

fn normalize_auth_base_path(mut url: Url) -> Url {
    let trimmed = url.path().trim_end_matches('/');
    let normalized = if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("{trimmed}/")
    };
    url.set_path(&normalized);
    url
}

fn load_auth_internal_base() -> Url {
    let raw = std::env::var("AUTH_INTERNAL_BASE")
        .unwrap_or_else(|_| "http://better_auth:3000/api/auth".to_string());
    let parsed = Url::parse(&raw).unwrap_or_else(|err| {
        panic!("AUTH_INTERNAL_BASE must be a valid absolute URL: {err}");
    });
    validate_internal_service_url(&parsed, "AUTH_INTERNAL_BASE");
    normalize_auth_base_path(parsed)
}

fn load_auth_session_url(auth_internal_base: &Url) -> Url {
    let default_session_url = auth_internal_base
        .join("get-session")
        .expect("AUTH_INTERNAL_BASE must allow appending get-session");
    let raw = std::env::var("AUTH_SESSION_URL").unwrap_or_else(|_| default_session_url.to_string());
    let parsed = Url::parse(&raw).unwrap_or_else(|err| {
        panic!("AUTH_SESSION_URL must be a valid absolute URL: {err}");
    });
    validate_internal_service_url(&parsed, "AUTH_SESSION_URL");
    if parsed.scheme() != auth_internal_base.scheme()
        || parsed.host_str() != auth_internal_base.host_str()
        || parsed.port_or_known_default() != auth_internal_base.port_or_known_default()
    {
        panic!("AUTH_SESSION_URL must share scheme/host/port with AUTH_INTERNAL_BASE");
    }
    if parsed.path() != default_session_url.path() {
        panic!("AUTH_SESSION_URL path must match AUTH_INTERNAL_BASE + /get-session");
    }
    parsed
}

fn auth_endpoint_url(auth_internal_base: &Url, endpoint: &str) -> Url {
    auth_internal_base
        .join(endpoint)
        .unwrap_or_else(|_| panic!("failed to build auth endpoint URL: {endpoint}"))
}

/// One product tier of the hosted lineup. Clients only ever see these ids;
/// which model serves a request is the router's call (see `Route`).
struct HostedTier {
    /// App-facing id (what clients send as `model`).
    alias: &'static str,
    /// Lowest plan that may use the tier ("free" < "pro" < "max").
    plan: &'static str,
}

/// The hosted lineup: `zwork-auto` (every plan) routes each run to the
/// cheapest model that can do it; `zwork-apex` is the strongest model, for
/// Pro and Max. Usage is metered in dollars of OpenRouter cost, so a route's
/// weight is simply what it costs (see `enforce_usage`). `zwork-free` only
/// ever runs on the `:free` models (no paid fallback, no escalation), so it
/// never touches the allowance; see `zwork_free_gate`.
const HOSTED_TIERS: &[HostedTier] = &[
    HostedTier { alias: "zwork-auto", plan: "free" },
    HostedTier { alias: "zwork-free", plan: "free" },
    HostedTier { alias: "zwork-apex", plan: "pro" },
];

/// Map a requested model id to its tier. Every retired tier id, and the
/// upstream ids older desktop builds sent, now land on the auto router.
fn hosted_tier(model: &str) -> Option<&'static HostedTier> {
    let alias = match model {
        "zwork-auto" | "zwork-flash" | "zwork-pro" | "zwork-ultra" | "zwork-ultimate"
        | "zwork-vision" | "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4.1-flash"
        | "deepseek-v4-pro" | "deepseek/deepseek-v4-flash-0731" | "deepseek/deepseek-v4.1-flash"
        | "z-ai/glm-5.3-flash" | "gemma4:31b" | "llama-3.2-90b-vision"
        | "meta-llama/llama-4-scout-17b-16e-instruct" => "zwork-auto",
        "zwork-apex" => "zwork-apex",
        "zwork-free" => "zwork-free",
        _ => return None,
    };
    HOSTED_TIERS.iter().find(|t| t.alias == alias)
}

fn plan_rank(plan: &str) -> u8 {
    match plan {
        "max" => 2,
        "pro" => 1,
        _ => 0,
    }
}

const DEEPSEEK_FLASH: &str = "deepseek/deepseek-v4.1-flash:floor";
const DEEPSEEK_1017: &str = "deepseek/deepseek-v4.1-flash-1017:floor";
const DEEPSEEK_1214: &str = "deepseek/deepseek-v4.1-flash-1214:floor";
const MIMO_PRO: &str = "xiaomi/mimo-v2.6-pro:floor";
const GEMINI_FLASH: &str = "google/gemini-3.8-flash:floor";
const GPT_SOL: &str = "openai/gpt-6.2-sol:floor";
const GPT_LUNA: &str = "openai/gpt-6-luna:floor";
const GLM_FLASH: &str = "z-ai/glm-5.3-flash:floor";
const CLAUDE_HAIKU: &str = "anthropic/claude-haiku-5.5:floor";
/// OpenRouter free models, in try order. No charge, but one limit for the
/// whole account (20 a minute; 1,000 a day once $10 of credits was bought),
/// so paid Flash backs them up. `ROUTER_FREE_MODEL_LIST` overrides it.
const FREE_MODELS: &[&str] = &[
    "nvidia/nemotron-3-ultra-550b-a55b:free",
    "meta/muse-ember-1.1:free",
    "google/gemma-4-31b-it:free",
];

fn free_model_list(env: Option<&str>) -> Vec<String> {
    let (list, dropped): (Vec<String>, Vec<String>) =
        env.unwrap_or("").split(',').map(str::trim).filter(|m| !m.is_empty()).map(str::to_string).partition(|m| m.ends_with(":free"));
    // A typo must never send free users to a paid model nobody bills them for.
    if !dropped.is_empty() {
        warn!("ROUTER_FREE_MODEL_LIST: ignoring {dropped:?}, only :free models are allowed");
    }
    if list.is_empty() { FREE_MODELS.iter().map(|m| m.to_string()).collect() } else { list }
}

/// Team-only models, served by NVIDIA's API: (app id, NVIDIA id, name).
/// NVIDIA's free API is for prototyping and may use prompts for training, so
/// only accounts with team access that accepted the notice reach them (see
/// `team_gate`), and their calls are logged with route `team` at $0.
const TEAM_MODELS: &[(&str, &str, &str)] = &[
    ("zwork-team-kimi", "moonshotai/kimi-k3.1-pro", "Kimi K3.1 Pro"),
    ("zwork-team-glm", "z-ai/glm-5.3-flash", "GLM 5.3 Flash"),
    ("zwork-team-mistral", "mistralai/mistral-large-4-1t-a52b", "Mistral Large 4"),
    ("zwork-team-minimax", "minimaxai/minimax-m3.1-flash", "MiniMax M3.1 Flash"),
    ("zwork-team-nemotron", "nvidia/nemotron-3-ultra-550b-a55b", "Nemotron 3 Ultra"),
];
const TEAM_TIER: HostedTier = HostedTier { alias: "zwork-team", plan: "free" };

/// The NVIDIA ids to try for a team model id: the one asked for, then the
/// other team models as failover. `None` for anything that isn't a team model.
fn team_candidates(model: &str) -> Option<Vec<String>> {
    let first = TEAM_MODELS.iter().find(|(id, _, _)| *id == model)?.1;
    Some(std::iter::once(first).chain(TEAM_MODELS.iter().map(|t| t.1).filter(|m| *m != first)).map(str::to_string).collect())
}

/// Whether this caller may use the team models: the server has an NVIDIA key,
/// the account has team access, and it accepted the notice.
fn team_gate(key_set: bool, user: Option<&AppUser>) -> Result<(), (StatusCode, String)> {
    let deny = |why: &str| Err((StatusCode::FORBIDDEN, why.to_string()));
    match user {
        _ if !key_set => deny("team_models_off"),
        None => deny("team_access_required"),
        Some(u) if !u.team_access => deny("team_access_required"),
        Some(u) if !u.team_accepted => deny("team_disclosure_required"),
        Some(_) => Ok(()),
    }
}

/// Fill in the team models an account sees: all of them with access and a
/// key, none otherwise.
fn with_team_models(nvidia_key: &str, mut user: AppUser) -> AppUser {
    user.team_models = if user.team_access && !nvidia_key.is_empty() {
        TEAM_MODELS.iter().map(|(id, _, name)| TeamModel { id: id.to_string(), name: name.to_string() }).collect()
    } else {
        Vec::new()
    };
    user
}

/// OpenRouter's provider, pointed at NVIDIA's API with its own key.
fn nvidia_provider(gw: &GatewayConfig, openrouter: &GatewayProvider) -> GatewayProvider {
    GatewayProvider {
        name: "NVIDIA".to_string(),
        base_url: gw.nvidia_base_url.clone(),
        api_key: gw.nvidia_api_key.clone(),
        ..openrouter.clone()
    }
}

/// Which model serves a run. Chosen on the run's first call and stored on
/// every request (`gateway_requests.route`), so a run stays on one model and
/// keeps its prompt cache warm; it only ever moves up (to `Vision` when images
/// show up, to `Escalated` when the run struggles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// DeepSeek V4.1 Flash 1214, then GLM Flash and 1017: the default for everything.
    Flash,
    /// Gemini Flash: runs with images in them.
    Vision,
    /// MiMo Pro: work the classifier judged hard, or a run that struggled.
    Escalated,
    /// A small slice of paid runs, to compare cost and completion against Flash.
    AbLuna,
    AbHaiku,
    AbGlm,
    /// The `zwork-apex` tier.
    Apex,
    /// Free-plan runs: OpenRouter's free models (see `route_models`), then
    /// paid Flash.
    Free,
}

impl Route {
    fn as_str(self) -> &'static str {
        match self {
            Route::Flash => "flash",
            Route::Vision => "vision",
            Route::Escalated => "escalated",
            Route::AbLuna => "ab-luna",
            Route::AbHaiku => "ab-haiku",
            Route::AbGlm => "ab-glm",
            Route::Apex => "apex",
            Route::Free => "free",
        }
    }

    fn parse(s: &str) -> Option<Route> {
        Some(match s {
            "flash" => Route::Flash,
            "vision" => Route::Vision,
            "escalated" => Route::Escalated,
            "ab-luna" => Route::AbLuna,
            "ab-haiku" => Route::AbHaiku,
            "ab-glm" => Route::AbGlm,
            "apex" => Route::Apex,
            "free" => Route::Free,
            _ => return None,
        })
    }

    /// OpenRouter ids to try, preferred first; later ones are failover.
    fn candidates(self) -> &'static [&'static str] {
        match self {
            Route::Flash => &[DEEPSEEK_1214, GLM_FLASH, DEEPSEEK_1017],
            Route::Vision => &[GEMINI_FLASH, MIMO_PRO],
            Route::Escalated => &[MIMO_PRO, DEEPSEEK_FLASH],
            Route::AbLuna => &[GPT_LUNA, DEEPSEEK_FLASH],
            Route::AbHaiku => &[CLAUDE_HAIKU, DEEPSEEK_FLASH],
            Route::AbGlm => &[GLM_FLASH, DEEPSEEK_FLASH],
            Route::Apex => &[GPT_SOL],
            // The paid fallback; `route_models` puts the free models first.
            Route::Free => &[DEEPSEEK_1214, GLM_FLASH, DEEPSEEK_1017],
        }
    }
}

fn run_hash(run_id: &str) -> usize {
    run_id.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize))
}

/// `percent` of runs, picked by run id, go to one of the A/B models.
fn ab_route(run_id: &str, percent: u64) -> Option<Route> {
    let h = run_hash(run_id);
    if run_id.is_empty() || (h % 100) as u64 >= percent {
        return None;
    }
    Some([Route::AbLuna, Route::AbHaiku, Route::AbGlm][(h / 100) % 3])
}

/// The request's conversation, in either wire shape.
fn request_messages(body: &Value) -> &[Value] {
    body.get("messages").and_then(|m| m.as_array()).map(Vec::as_slice).unwrap_or(&[])
}

fn request_has_tools(body: &Value) -> bool {
    body.get("tools").and_then(|t| t.as_array()).is_some_and(|t| !t.is_empty())
}

/// An image in the newest messages: those after the model's last reply (the
/// user's new message, or the tool results it is about to read). Older
/// screenshots in the history don't count.
fn latest_has_images(body: &Value) -> bool {
    let messages = request_messages(body);
    let start = messages
        .iter()
        .rposition(|m| m.get("role").and_then(|r| r.as_str()) == Some("assistant"))
        .map_or(0, |i| i + 1);
    messages[start..].iter().any(|m| value_has_images(m))
}

/// An image anywhere in the conversation (OpenAI `image_url`, Anthropic
/// `image`, Responses-style `input_image`).
#[cfg(test)]
fn request_has_images(body: &Value) -> bool {
    request_messages(body).iter().any(value_has_images)
}

fn value_has_images(v: &Value) -> bool {
    match v {
        Value::Array(items) => items.iter().any(value_has_images),
        Value::Object(obj) => {
            matches!(obj.get("type").and_then(|t| t.as_str()), Some("image_url" | "image" | "input_image"))
                || obj.values().any(value_has_images)
        }
        _ => false,
    }
}

fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// What the classifier reads: the end of the latest user message, without
/// the app's `<turn-context>` block. The desktop app puts its own context
/// (earlier work, crew, skills, headlines) in front of what the user typed,
/// so the user's words are at the end.
fn classifier_input(body: &Value) -> String {
    const TAIL_CHARS: usize = 2000;
    let text = request_messages(body)
        .iter()
        .rev()
        .filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("user"))
        .map(|m| match m.get("content") {
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                .filter(|t| !t.trim_start().starts_with("<turn-context>"))
                .collect::<Vec<_>>()
                .join("\n"),
            Some(other) => content_text(other),
            None => String::new(),
        })
        .map(|t| strip_turn_context(&t))
        .find(|t| !t.trim().is_empty())
        .unwrap_or_default();
    let chars: Vec<char> = text.trim().chars().collect();
    chars[chars.len().saturating_sub(TAIL_CHARS)..].iter().collect()
}

fn strip_turn_context(text: &str) -> String {
    let mut out = text.to_string();
    while let (Some(start), Some(end)) = (out.find("<turn-context>"), out.find("</turn-context>")) {
        if end < start {
            break;
        }
        out.replace_range(start..end + "</turn-context>".len(), "");
    }
    out
}

/// Signs in the request itself that a run is stuck: the same tool call made
/// over and over, or most recent tool results being errors.
#[derive(Debug, Default, PartialEq)]
struct StruggleSignals {
    /// Longest stretch of one identical tool call made back to back, among
    /// the last 8. Looking again between actions (capture, act, capture) is
    /// normal work, so only calls in a row count.
    repeated_call: usize,
    /// Errors among the last 6 tool results.
    recent_errors: usize,
}

fn struggle_signals(body: &Value) -> StruggleSignals {
    let mut calls: Vec<String> = Vec::new();
    let mut results: Vec<bool> = Vec::new();
    for msg in request_messages(body) {
        let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("");
        // OpenAI shape: assistant `tool_calls`, then `tool` messages.
        for call in msg.get("tool_calls").and_then(|c| c.as_array()).into_iter().flatten() {
            let f = call.get("function").unwrap_or(&Value::Null);
            calls.push(format!("{}|{}", f.get("name").and_then(|n| n.as_str()).unwrap_or(""), f.get("arguments").map(|a| a.to_string()).unwrap_or_default()));
        }
        if role == "tool" {
            results.push(looks_like_error(&content_text(msg.get("content").unwrap_or(&Value::Null))));
        }
        // Anthropic shape: `tool_use` / `tool_result` content blocks.
        for block in msg.get("content").and_then(|c| c.as_array()).into_iter().flatten() {
            match block.get("type").and_then(|t| t.as_str()) {
                Some("tool_use") => calls.push(format!(
                    "{}|{}",
                    block.get("name").and_then(|n| n.as_str()).unwrap_or(""),
                    block.get("input").map(|a| a.to_string()).unwrap_or_default()
                )),
                Some("tool_result") => results.push(
                    block.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false)
                        || looks_like_error(&content_text(block.get("content").unwrap_or(&Value::Null))),
                ),
                _ => {}
            }
        }
    }
    let recent_calls = &calls[calls.len().saturating_sub(8)..];
    let mut repeated_call = 0;
    let mut streak = 0;
    for (i, c) in recent_calls.iter().enumerate() {
        streak = if i > 0 && recent_calls[i - 1] == *c { streak + 1 } else { 1 };
        repeated_call = repeated_call.max(streak);
    }
    let recent_errors = results[results.len().saturating_sub(6)..].iter().filter(|e| **e).count();
    StruggleSignals { repeated_call, recent_errors }
}

/// Tool results in the OpenAI shape carry no error flag, so go by the text.
fn looks_like_error(text: &str) -> bool {
    let head: String = text.trim_start().chars().take(160).collect::<String>().to_ascii_lowercase();
    head.starts_with("error") || head.contains("error:") || head.contains("failed") || head.contains("not found")
}

/// Whether a run should move up to the stronger model mid-way.
fn should_escalate(signals: &StruggleSignals, calls_in_run: i64, escalate_after_calls: i64) -> Option<&'static str> {
    if signals.repeated_call >= 3 {
        Some("repeated_tool_call")
    } else if signals.recent_errors >= 3 {
        Some("tool_errors")
    } else if escalate_after_calls > 0 && calls_in_run >= escalate_after_calls {
        Some("long_run")
    } else {
        None
    }
}

/// Whether an escalated run goes back to Flash. Only runs the classifier
/// escalated hand back (a struggling run stays on the stronger model), only
/// once, and not while the run carries images.
fn should_hand_back(first_escalation: Option<&str>, escalated_calls: i64, handed_back: bool, has_images: bool, after: i64) -> bool {
    after > 0 && !handed_back && !has_images && first_escalation == Some("classifier") && escalated_calls >= after
}

const CLASSIFIER_PROMPT: &str = "You route requests for an AI assistant that works on the user's computer (files, apps, browser, documents). \
Reply with one word. HARD: the task needs a strong model, such as multi-step research, writing or fixing substantial code, \
complex analysis, careful planning across many steps, or long documents that must be right. \
EASY: a small fast model can do it, such as conversation, a quick question, a short piece of writing, \
a simple edit, one lookup, or a simple action in a file or app. Most requests are EASY: say HARD only when a small model \
would likely get it wrong. The message may start with context the app adds (earlier work, notes, headlines); judge only \
the user's request, which comes last.";

/// Ask the cheap model whether the run's first message needs the stronger
/// one. Costs a few hundredths of a cent; any failure or timeout reads as
/// "easy". Returns the verdict and what the call cost.
async fn classify_needs_strong_model(state: &AppState, text: &str) -> (bool, Option<f64>) {
    let Some(provider) = state.gateway.providers.iter().find(|p| p.protocol == GatewayProtocol::OpenAi) else {
        return (false, None);
    };
    if text.trim().is_empty() {
        return (false, None);
    }
    let body = serde_json::json!({
        "model": DEEPSEEK_FLASH,
        "messages": [
            { "role": "system", "content": CLASSIFIER_PROMPT },
            { "role": "user", "content": text },
        ],
        "max_tokens": 16,
        "temperature": 0,
        "reasoning": { "enabled": false },
        "usage": { "include": true },
    });
    let resp = state
        .http_client
        .post(format!("{}/chat/completions", provider.base_url.trim_end_matches('/')))
        .header("Authorization", format!("Bearer {}", provider.api_key))
        .header("X-Title", "zWork Router")
        .header("HTTP-Referer", "https://tryzwork.app")
        .timeout(std::time::Duration::from_secs(4))
        .json(&body)
        .send()
        .await;
    let Ok(resp) = resp else { return (false, None) };
    let Ok(json) = resp.json_capped::<Value>(http_body::SMALL).await else { return (false, None) };
    let verdict = json
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    (verdict.contains("HARD"), usage_cost(&json))
}

/// Runs a free user has had escalated to the stronger model in 30 days.
async fn free_escalations_used(state: &AppState, user_id: &str) -> Result<i64, StatusCode> {
    sqlx::query_scalar(
        r#"
        SELECT COUNT(DISTINCT run_id)
        FROM gateway_requests
        WHERE user_id = $1
          AND route = 'escalated'
          AND created_at >= NOW() - INTERVAL '30 days'
        "#,
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// The user's free-route calls since midnight UTC (uses the user/created_at
/// index). A failed lookup counts as 0: the free route costs us nothing.
async fn free_calls_today(state: &AppState, user_id: &str) -> i64 {
    let midnight = Utc::now().date_naive().and_hms_opt(0, 0, 0).unwrap_or_default().and_utc();
    sqlx::query_scalar("SELECT COUNT(*) FROM gateway_requests WHERE user_id = $1 AND created_at >= $2 AND route = 'free'")
        .bind(user_id)
        .bind(midnight)
        .fetch_one(&state.db)
        .await
        .unwrap_or(0)
}

/// Whether a user still gets the free route today.
fn free_route_allowed(used_today: i64, cap: i64) -> bool {
    used_today < cap
}

/// `zwork-free` never falls back to a billed model, so whatever would have
/// moved a `zwork-auto` run to Flash refuses it instead, with a code the app
/// turns into plain words.
async fn zwork_free_gate(state: &AppState, user: Option<&AppUser>, body: &Value) -> Result<(), (StatusCode, String)> {
    let Some(user) = user else {
        return Err((StatusCode::UNAUTHORIZED, "not_signed_in".to_string()));
    };
    if !state.gateway.free_models || state.gateway.free_model_list.is_empty() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "free_models_off".to_string()));
    }
    // We can't confirm the free models read images, and a 404 would hold the
    // model for everyone (`free_hold`).
    if latest_has_images(body) {
        return Err((StatusCode::BAD_REQUEST, "free_model_no_images".to_string()));
    }
    // Every free model on hold (say OpenRouter's account-wide limit): refuse
    // before the request row is written, so a call that can't be answered
    // doesn't use up one of the user's free calls for the day.
    let all_on_hold = {
        let holds = FREE_COOLDOWN.lock().unwrap_or_else(|e| e.into_inner());
        all_free_on_hold(&holds, &state.gateway.free_model_list, Utc::now())
    };
    if all_on_hold {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "free_models_busy".to_string()));
    }
    if !free_route_allowed(free_calls_today(state, &user.user_id).await, state.gateway.free_per_user_daily) {
        return Err((StatusCode::TOO_MANY_REQUESTS, "free_daily_limit_reached".to_string()));
    }
    Ok(())
}

/// Whether no free model can be tried right now.
fn all_free_on_hold(holds: &std::collections::BTreeMap<String, DateTime<Utc>>, models: &[String], now: DateTime<Utc>) -> bool {
    !models.is_empty() && models.iter().all(|m| free_on_hold(holds, m, now).is_some())
}

/// The cheap route a run starts on. Signed-in free users run on the free
/// models (unless `ROUTER_FREE_MODELS=0`); the public demo (no user) and
/// paid plans stay on Flash. A call with an image in its newest messages
/// also stays on Flash: we can't confirm the free models read images.
fn base_route(signed_in: bool, paid: bool, free_models: bool, has_images: bool) -> Route {
    if signed_in && !paid && free_models && !has_images { Route::Free } else { Route::Flash }
}

/// Pick the route for a request, and say why (stored with the request).
///
/// - `zwork-apex` is always Sol.
/// - A run keeps the route of its earlier calls; it moves up to `Escalated`
///   when the request shows it struggling. Images stay on Flash, whose models
///   all read them, unless `vision_for_images` sends them to `Vision`.
///   A run the classifier escalated goes back to Flash once, after
///   `escalated_handback_calls` calls on the stronger model.
/// - A new run is escalated when the classifier calls it hard, and otherwise
///   runs on Flash (or, for a
///   small slice of paid runs, an A/B model).
///
/// Only agent requests (ones that carry tools) are classified or escalated,
/// so plain chat, the web app's included, always stays on the cheap model.
/// Paid plans escalate freely; free users get `free_escalations_30d` runs.
async fn choose_route(
    state: &AppState,
    tier: &HostedTier,
    user: Option<&AppUser>,
    run_id: &str,
    kind: RequestKind,
    body: &Value,
) -> (Route, Value) {
    if tier.alias == "zwork-apex" {
        return (Route::Apex, serde_json::json!({ "reason": "apex" }));
    }
    if tier.alias == "zwork-free" {
        return (Route::Free, serde_json::json!({ "reason": "zwork_free" }));
    }
    let has_tools = request_has_tools(body);
    // Every Flash model reads images, so a screenshot only moves a run to
    // the Vision route when `ROUTER_VISION_FOR_IMAGES` is on.
    let has_images = latest_has_images(body);
    let to_vision = has_images && state.gateway.vision_for_images;
    let paid = user.is_some_and(|u| plan_rank(&u.tier) > 0);
    let mut base = base_route(user.is_some(), paid, state.gateway.free_models, has_images);
    if let (Route::Free, Some(u)) = (base, user) {
        if !free_route_allowed(free_calls_today(state, &u.user_id).await, state.gateway.free_per_user_daily) {
            base = Route::Flash;
        }
    }

    let (prior, calls_in_run): (Option<String>, i64) = match user {
        Some(u) => sqlx::query_as(
            r#"
            SELECT
              (SELECT route FROM gateway_requests
                WHERE user_id = $1 AND run_id = $2 AND route IS NOT NULL
                ORDER BY created_at DESC LIMIT 1),
              (SELECT COUNT(*) FROM gateway_requests WHERE user_id = $1 AND run_id = $2)
            "#,
        )
        .bind(&u.user_id)
        .bind(run_id)
        .fetch_one(&state.db)
        .await
        .unwrap_or((None, 0)),
        None => (None, 0),
    };
    // Free and Flash runs follow `base`, so ROUTER_FREE_MODELS=0 or an upgrade
    // mid-run moves a run to Flash, and a free run that went to Flash for a
    // screenshot comes back to Free on its next text-only call.
    let prior = prior.as_deref().and_then(Route::parse).map(|r| if matches!(r, Route::Free | Route::Flash) { base } else { r });

    let can_escalate = || async {
        match user {
            None => false,
            Some(_) if paid => true,
            Some(u) => free_escalations_used(state, &u.user_id)
                .await
                .is_ok_and(|n| n < state.gateway.free_escalations_30d),
        }
    };

    if prior == Some(Route::Escalated) {
        let after = state.gateway.escalated_handback_calls;
        if let (Some(u), true) = (user, after > 0 && !has_images) {
            let (first, escalated_calls, handed_back): (Option<String>, i64, bool) = sqlx::query_as(
                r#"
                SELECT
                  (SELECT routing_decision->'why'->>'reason' FROM gateway_requests
                    WHERE user_id = $1 AND run_id = $2 AND route = 'escalated'
                    ORDER BY created_at ASC LIMIT 1),
                  (SELECT COUNT(*) FROM gateway_requests
                    WHERE user_id = $1 AND run_id = $2 AND route = 'escalated'),
                  EXISTS(SELECT 1 FROM gateway_requests
                    WHERE user_id = $1 AND run_id = $2 AND routing_decision->'why'->>'reason' = 'handback')
                "#,
            )
            .bind(&u.user_id)
            .bind(run_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or((None, 0, true));
            if should_hand_back(first.as_deref(), escalated_calls, handed_back, has_images, after) {
                return (base, serde_json::json!({ "reason": "handback", "escalated_calls": escalated_calls }));
            }
        }
        return (Route::Escalated, serde_json::json!({ "reason": "sticky" }));
    }

    if let Some(route) = prior.or((kind == RequestKind::Continuation).then_some(base)) {
        if has_tools {
            let signals = struggle_signals(body);
            if let Some(why) = should_escalate(&signals, calls_in_run, state.gateway.escalate_after_calls) {
                if can_escalate().await {
                    return (
                        Route::Escalated,
                        serde_json::json!({ "reason": why, "from": route.as_str(), "calls_in_run": calls_in_run }),
                    );
                }
            }
        }
        if to_vision && matches!(route, Route::Flash | Route::Free | Route::AbLuna | Route::AbHaiku | Route::AbGlm) {
            return (Route::Vision, serde_json::json!({ "reason": "images", "from": route.as_str() }));
        }
        return (route, serde_json::json!({ "reason": "sticky" }));
    }

    if has_tools && can_escalate().await {
        let (hard, cost) = classify_needs_strong_model(state, &classifier_input(body)).await;
        if hard {
            return (Route::Escalated, serde_json::json!({ "reason": "classifier", "classifier_cost_usd": cost }));
        }
        if to_vision {
            return (Route::Vision, serde_json::json!({ "reason": "images", "classifier_cost_usd": cost }));
        }
        if let Some(ab) = ab_route(run_id, if paid { state.gateway.router_ab_percent } else { 0 }) {
            return (ab, serde_json::json!({ "reason": "ab_test", "classifier_cost_usd": cost }));
        }
        return (base, serde_json::json!({ "reason": "classifier_easy", "classifier_cost_usd": cost }));
    }
    if to_vision {
        return (Route::Vision, serde_json::json!({ "reason": "images" }));
    }
    (base, serde_json::json!({ "reason": "default" }))
}

/// The router's only upstream is OpenRouter. It is registered twice: the
/// OpenAI Chat Completions shape (current desktop and web clients) and the
/// Anthropic Messages shape (older desktop builds and the public demo).
fn load_gateway_providers() -> Vec<GatewayProvider> {
    let api_key = std::env::var("OPENROUTER_API_KEY").unwrap_or_default();
    if api_key.trim().is_empty() {
        return Vec::new();
    }
    let cheapest = DEEPSEEK_FLASH.to_string();
    let provider = |base_url: String, protocol| GatewayProvider {
        name: "OpenRouter".to_string(),
        base_url,
        api_key: api_key.clone(),
        primary_model: cheapest.clone(),
        fallback_model: cheapest.clone(),
        protocol,
    };
    vec![
        provider(env_or("OPENROUTER_BASE_URL", "https://openrouter.ai/api/v1"), GatewayProtocol::OpenAi),
        // POST {base}/v1/messages.
        provider(env_or("OPENROUTER_ANTHROPIC_BASE_URL", "https://openrouter.ai/api"), GatewayProtocol::Anthropic),
    ]
}

/// The sticky-routing key: the chat, so turn two lands on the provider that
/// cached turn one's prefix. A run id changes every turn; it is only the
/// fallback for callers that don't say which chat they are.
fn cache_session_id(headers: &HeaderMap, run_id: &str) -> String {
    header_str(headers, "x-zwork-chat-id").unwrap_or_else(|| run_id.to_string())
}

/// A route's models in try order: a free run tries the free models first.
/// `zwork-free` gets only those, so it is never billed.
fn route_models(free_list: &[String], route: Route, tier: &HostedTier) -> Vec<String> {
    let free = if route == Route::Free { free_list.to_vec() } else { Vec::new() };
    if tier.alias == "zwork-free" {
        return free;
    }
    free.into_iter().chain(route.candidates().iter().map(|m| m.to_string())).collect()
}

/// The error when every candidate failed. On `zwork-free` that means the
/// free models are busy or rate-limited, which the app says in plain words.
fn upstreams_failed(tier: &HostedTier, failures: &[String]) -> (StatusCode, String) {
    let detail = format!("router_upstreams_failed: {}", failures.join(" | "));
    // Lead with why, so the app can say it's zWork's account (not the person's)
    // without parsing the rest. Even on zwork-free: "busy, wait" would be wrong.
    if let Some(reason) = router_failure_reason(failures) {
        return (StatusCode::BAD_GATEWAY, format!("{reason}; {detail}"));
    }
    if tier.alias == "zwork-free" {
        return (StatusCode::SERVICE_UNAVAILABLE, "free_models_busy".to_string());
    }
    (StatusCode::BAD_GATEWAY, detail)
}

/// Why every candidate failed, when it's zWork's provider account and not the
/// request: out of credit (any 402), or the key was refused (any 401, or every
/// candidate 403). A failure reads `<provider>:<model> <status> <body>`.
fn router_failure_reason(failures: &[String]) -> Option<&'static str> {
    let codes: Vec<Option<u16>> = failures.iter().map(|f| f.split_whitespace().nth(1).and_then(|t| t.parse().ok())).collect();
    if codes.contains(&Some(402)) {
        Some("router_out_of_credit")
    } else if codes.contains(&Some(401))
        // A moderation 403 ("your input was flagged") is about the request, not the key.
        || (!codes.is_empty() && codes.iter().all(|c| *c == Some(403)) && !failures.iter().any(|f| f.contains("flagged")))
    {
        Some("router_key_rejected")
    } else {
        None
    }
}

/// NVIDIA rejects OpenRouter's own request fields with a 400.
fn strip_openrouter_fields(body: &mut Value) {
    if let Some(obj) = body.as_object_mut() {
        obj.remove("session_id");
        obj.remove("usage");
    }
}

/// Key in `FREE_COOLDOWN` for OpenRouter's own account-wide free limit.
const FREE_ROUTE: &str = "*";

/// Free models (or `FREE_ROUTE`, all of them) that answered 429, and when to
/// try again, so a used-up quota isn't hit on every call.
/// shortcut: in memory, per process; each replica learns a 429 on its own and a restart forgets. Move to the DB if we run several replicas.
static FREE_COOLDOWN: std::sync::Mutex<std::collections::BTreeMap<String, DateTime<Utc>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// What a failed call to a free model puts on hold, and until when.
/// - 404 (model gone) or a 429 with `error.metadata.provider_code` (or
///   `provider_name`, the upstream provider is busy): that model, for 60s.
/// - Any other 429 is OpenRouter's account limit, shared by every free model:
///   all of them, until `X-RateLimit-Reset` (epoch ms), or 60s without it.
fn free_hold(model: &str, status: StatusCode, reset: Option<&str>, body: &str, now: DateTime<Utc>) -> Option<(String, DateTime<Utc>)> {
    if !model.ends_with(":free") {
        return None;
    }
    if status == StatusCode::NOT_FOUND {
        return Some((model.to_string(), now + Duration::seconds(60)));
    }
    if status != StatusCode::TOO_MANY_REQUESTS {
        return None;
    }
    let meta = serde_json::from_str::<Value>(body).ok().and_then(|j| j.pointer("/error/metadata").cloned());
    let from_provider = meta.is_some_and(|m| ["provider_code", "provider_name"].iter().any(|k| m.get(*k).is_some_and(|v| !v.is_null())));
    if from_provider {
        return Some((model.to_string(), now + Duration::seconds(60)));
    }
    let until = reset
        .and_then(|v| v.trim().parse::<i64>().ok())
        // Seconds if it's too small to be milliseconds.
        .and_then(|n| if n < 100_000_000_000 { n.checked_mul(1000) } else { Some(n) })
        .and_then(DateTime::from_timestamp_millis)
        .filter(|t| *t > now)
        .unwrap_or(now + Duration::seconds(60));
    Some((FREE_ROUTE.to_string(), until.min(now + Duration::days(1))))
}

/// `Some(until)` while a free model is on hold.
fn free_on_hold(holds: &std::collections::BTreeMap<String, DateTime<Utc>>, model: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if !model.ends_with(":free") {
        return None;
    }
    [FREE_ROUTE, model].iter().filter_map(|k| holds.get(*k)).filter(|t| **t > now).max().copied()
}

/// Skip message for a free model on hold, for the request's failure list.
fn free_skip(model: &str) -> Option<String> {
    let holds = FREE_COOLDOWN.lock().unwrap_or_else(|e| e.into_inner());
    free_on_hold(&holds, model, Utc::now()).map(|t| format!("{model}: skipped, free quota used up until {}", t.to_rfc3339()))
}

/// Remember a 429 or 404 from a free model.
fn note_free_failure(model: &str, status: StatusCode, reset: Option<&str>, body: &str) {
    let now = Utc::now();
    let Some((key, until)) = free_hold(model, status, reset, body, now) else { return };
    warn!("free model {model} answered {status}; holding {key} until {until}");
    let mut holds = FREE_COOLDOWN.lock().unwrap_or_else(|e| e.into_inner());
    holds.retain(|_, t| *t > now);
    holds.insert(key, until);
}

/// Ask OpenRouter to report the billed cost in the response's `usage`, pass
/// the effort level through as its unified `reasoning` parameter, and send
/// `session` as `session_id` so every call of a chat goes to the same
/// provider and reuses its prompt cache.
fn prepare_upstream_body(body: &mut Value, model: &str, session: &str) {
    let Some(obj) = body.as_object_mut() else { return };
    obj.insert("model".to_string(), Value::String(model.to_string()));
    if !session.is_empty() && !obj.contains_key("session_id") {
        obj.insert("session_id".to_string(), Value::String(session.chars().take(256).collect()));
    }
    obj.insert("usage".to_string(), serde_json::json!({ "include": true }));
    // Effort may arrive as OpenAI's `reasoning_effort`; OpenRouter's own
    // `reasoning.effort` wins when both are set.
    if let Some(effort) = obj.remove("reasoning_effort").and_then(|v| v.as_str().map(str::to_string)) {
        if !obj.contains_key("reasoning") && is_effort(&effort) {
            obj.insert("reasoning".to_string(), serde_json::json!({ "effort": effort }));
        }
    }
    // Clients turn reasoning off for side calls (summaries, titles); Sol
    // rejects that with a 400, so let it reason at its default.
    if model == GPT_SOL {
        let off = obj.get("reasoning").is_some_and(|r| r["effort"] == "none" || r["enabled"] == false);
        if off {
            obj.remove("reasoning");
        }
    }
}

fn is_effort(effort: &str) -> bool {
    matches!(effort, "low" | "medium" | "high" | "xhigh" | "max")
}

#[derive(Deserialize)]
struct TelemetryPayload {
    event: String,
    session_id: Option<String>,
    properties: Value,
    ts: i64,
}

#[derive(Serialize, Deserialize, sqlx::FromRow)]
struct User {
    id: Uuid,
    google_id: String,
    email: String,
    name: String,
    #[serde(rename = "picture_url")]
    #[sqlx(rename = "picture_url")]
    picture_url: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    tier: String,
    #[serde(rename = "subscription_id")]
    #[sqlx(rename = "subscription_id")]
    subscription_id: Option<String>,
    #[serde(rename = "subscription_status")]
    #[sqlx(rename = "subscription_status")]
    subscription_status: Option<String>,
    #[serde(rename = "subscription_end_date")]
    #[sqlx(rename = "subscription_end_date")]
    subscription_end_date: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct CreateUserRequest {
    google_id: String,
    email: String,
    name: String,
    picture_url: Option<String>,
}

#[derive(Deserialize)]
struct UpdateTierRequest {
    tier: String,
    subscription_id: Option<String>,
    subscription_status: Option<String>,
    subscription_end_date: Option<String>,
}

#[derive(Clone, Deserialize)]
struct BetterAuthUser {
    id: String,
    email: Option<String>,
    name: Option<String>,
    /// Whether the sign-in provider confirmed this person owns `email`
    /// (Better Auth's `emailVerified`, Google's `email_verified`). `None`
    /// when the source doesn't say.
    #[serde(default, rename = "emailVerified")]
    email_verified: Option<bool>,
}

#[derive(Deserialize)]
struct BetterAuthSession {
    user: BetterAuthUser,
}

#[derive(Clone, Serialize, Deserialize, sqlx::FromRow)]
struct AppUser {
    user_id: String,
    email: String,
    name: String,
    tier: String,
    coupon_code: Option<String>,
    stripe_customer_id: Option<String>,
    subscription_id: Option<String>,
    subscription_status: Option<String>,
    subscription_price_id: Option<String>,
    subscription_current_period_end: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    /// Redeemed a team code and wasn't revoked since.
    #[serde(default)]
    team_access: bool,
    /// Accepted the team models notice (see `team_gate`).
    #[serde(default)]
    team_accepted: bool,
    /// Filled by `with_team_models`; empty unless the account can use them.
    #[sqlx(skip)]
    #[serde(default)]
    team_models: Vec<TeamModel>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct TeamModel {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct CouponRedeemRequest {
    code: String,
}

#[derive(Deserialize)]
struct DesktopAuthStartQuery {
    port: u16,
    error: Option<String>,
    error_description: Option<String>,
    nonce: Option<String>,
}

#[derive(Deserialize, sqlx::FromRow)]
struct DesktopOauthState {
    state: String,
    port: i32,
    expires_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct GoogleCallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct GoogleTokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct GoogleUserInfo {
    sub: String,
    email: String,
    name: Option<String>,
    #[serde(default)]
    email_verified: Option<bool>,
}

#[derive(Deserialize)]
struct DesktopAuthExchangeRequest {
    code: String,
}

#[derive(Serialize)]
struct DesktopAuthExchangeResponse {
    token: String,
    user: AppUser,
}

#[derive(Deserialize)]
struct DesktopEmailSignInRequest {
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct DesktopEmailSignUpRequest {
    name: String,
    email: String,
    password: String,
    callback_url: Option<String>,
}

#[derive(Serialize)]
struct DesktopEmailSignUpResponse {
    ok: bool,
    verification_required: bool,
    message: String,
}

#[derive(Deserialize)]
struct BillingCheckoutRequest {
    success_url: String,
    cancel_url: String,
    annual: Option<bool>,
    tier: Option<String>,
}

#[derive(Deserialize)]
struct BillingPortalRequest {
    return_url: String,
}

#[derive(Serialize)]
struct BillingSessionResponse {
    url: String,
}

#[derive(Deserialize, sqlx::FromRow)]
struct AnalyticsDayRow {
    day: NaiveDate,
    roots: i64,
    continuations: i64,
}

#[derive(sqlx::FromRow)]
struct ProviderAggregateRow {
    provider_name: String,
    requests_7d: i64,
    roots_7d: i64,
    continuations_7d: i64,
    total_tokens_7d: i64,
    prompt_tokens_7d: i64,
    completion_tokens_7d: i64,
}

#[derive(sqlx::FromRow)]
struct ProviderSnapshotRow {
    provider_name: String,
    last_model_id: Option<String>,
    last_status: Option<i32>,
    requests_limit_day: Option<i64>,
    requests_remaining_day: Option<i64>,
    requests_reset_day_seconds: Option<i64>,
    tokens_limit_minute: Option<i64>,
    tokens_remaining_minute: Option<i64>,
    tokens_reset_minute_seconds: Option<i64>,
    observed_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct AnalyticsDay {
    day: String,
    roots: i64,
    continuations: i64,
}

#[derive(Serialize)]
struct AnalyticsSummary {
    user: AppUser,
    router_label: String,
    root_requests_today: i64,
    continuation_requests_today: i64,
    active_runs: i64,
    root_requests_total: i64,
    continuation_requests_total: i64,
    five_hour_limit: i64,
    five_hour_used: i64,
    weekly_limit: i64,
    weekly_used: i64,
    /// When new tasks are allowed again; None while under both budgets.
    refills_at: Option<String>,
    /// Runs a free user may still have escalated to the stronger model in
    /// this 30 days; None on paid plans.
    free_escalations_left: Option<i64>,
    free_escalations_limit: i64,
    past_week: Vec<AnalyticsDay>,
    past_month: Vec<AnalyticsDay>,
    past_year: Vec<AnalyticsDay>,
    managed_gateway_ready: bool,
    managed_gateway_status: String,
    billing_enabled: bool,
    billing_status: String,
    owner_provider_overview: Vec<ProviderOverview>,
    api_url: String,
    analytics_url: String,
    db_url: String,
}

#[derive(Serialize)]
struct ProviderOverview {
    provider_name: String,
    requests_7d: i64,
    roots_7d: i64,
    continuations_7d: i64,
    total_tokens_7d: i64,
    prompt_tokens_7d: i64,
    completion_tokens_7d: i64,
    last_model_id: Option<String>,
    last_status: Option<i32>,
    last_observed_at: Option<String>,
    requests_limit_day: Option<i64>,
    requests_remaining_day: Option<i64>,
    requests_reset_day_seconds: Option<i64>,
    tokens_limit_minute: Option<i64>,
    tokens_remaining_minute: Option<i64>,
    tokens_reset_minute_seconds: Option<i64>,
}

// Admin API Response Structs
#[derive(Clone, Serialize)]
struct AdminMetricsOverview {
    total_users: i64,
    active_users_30d: i64,
    active_users_7d: i64,
    new_users_this_week: i64,
    new_users_this_month: i64,
    churn_rate: f64,
    paid_users: i64,
    mrr: f64,
    arpu: f64,
    free_to_paid_conversion: f64,
    total_prompt_tokens: i64,
    total_completion_tokens: i64,
    estimated_cost_usd: f64,
}

#[derive(Clone, Serialize)]
struct AdminUserRow {
    user_id: String,
    email: String,
    name: String,
    tier: String,
    created_at: DateTime<Utc>,
    last_activity: Option<DateTime<Utc>>,
    total_requests: i64,
    total_prompt_tokens: i64,
    total_completion_tokens: i64,
    estimated_cost_usd: f64,
    stripe_customer_id: Option<String>,
    subscription_status: Option<String>,
    runs_30d: i64,
    scheduled_runs_30d: i64,
    /// App version of the user's latest tagged request.
    app_version: Option<String>,
    /// Free months of Pro an admin gave: when they end (past = over) and why.
    free_pro_until: Option<DateTime<Utc>>,
    free_pro_note: Option<String>,
    /// Since when they have team access (see TEAM_MODELS); none if never or revoked.
    team_access_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Serialize)]
struct AdminUsageByTime {
    date: NaiveDate,
    requests: i64,
    roots: i64,
    continuations: i64,
    prompt_tokens: i64,
    completion_tokens: i64,
    tokens: i64,
}

#[derive(Clone, Serialize)]
struct AdminUsageByModel {
    provider_name: Option<String>,
    model_id: String,
    requests: i64,
    prompt_tokens: i64,
    completion_tokens: i64,
    tokens: i64,
    percentage: f64,
}

#[derive(Clone, Serialize)]
struct AdminBillingMetrics {
    mrr: f64,
    arr: f64,
    total_revenue: f64,
    active_subscriptions: i64,
    churned_this_month: i64,
    churn_revenue: f64,
}

#[derive(Clone, Deserialize)]
struct AdminUpdatePlanRequest {
    tier: String,
}

// -- Web chat structs --

#[derive(Debug, Serialize, sqlx::FromRow)]
struct WebChat {
    id: Uuid,
    user_id: String,
    title: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct WebChatMessage {
    id: Uuid,
    chat_id: Uuid,
    role: String,
    content: String,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct CreateWebChatPayload {
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UpdateWebChatPayload {
    title: String,
}

#[derive(Debug, Deserialize)]
struct AddWebChatMessagePayload {
    role: String,
    content: String,
}

// -- Composio structs --

#[derive(Deserialize)]
struct ComposioConnectRequest {
    app: String,
}

#[derive(Deserialize)]
struct ComposioDisconnectRequest {
    app: String,
}

fn composio_request_headers(api_key: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_str(api_key).unwrap_or_else(|_| HeaderValue::from_static("")),
    );
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers
}

fn composio_app_display_map() -> HashMap<String, (String, String, String)> {
    let mut m = HashMap::new();
    m.insert("gmail".into(), ("Gmail".into(), "mail".into(), "#EA4335".into()));
    m.insert("googlecalendar".into(), ("Google Calendar".into(), "calendar".into(), "#4285F4".into()));
    m.insert("slack".into(), ("Slack".into(), "hash".into(), "#4A154B".into()));
    m.insert("notion".into(), ("Notion".into(), "book-open".into(), "#000000".into()));
    m.insert("googledrive".into(), ("Google Drive".into(), "folder".into(), "#0F9D58".into()));
    m.insert("github".into(), ("GitHub".into(), "git-branch".into(), "#24292F".into()));
    m.insert("jira".into(), ("Jira".into(), "layers".into(), "#0052CC".into()));
    m.insert("trello".into(), ("Trello".into(), "layout-grid".into(), "#0079BF".into()));
    m.insert("todoist".into(), ("Todoist".into(), "check-square".into(), "#E44332".into()));
    m.insert("linear".into(), ("Linear".into(), "zap".into(), "#5E6AD2".into()));
    m.insert("asana".into(), ("Asana".into(), "target".into(), "#F06A6A".into()));
    m.insert("hubspot".into(), ("HubSpot".into(), "circle-dot".into(), "#FF7A59".into()));
    m.insert("outlook".into(), ("Outlook".into(), "mail".into(), "#0078D4".into()));
    m.insert("one_drive".into(), ("OneDrive".into(), "folder".into(), "#0078D4".into()));
    m.insert("excel".into(), ("Excel".into(), "table".into(), "#217346".into()));
    m.insert("microsoft_teams".into(), ("Microsoft Teams".into(), "hash".into(), "#6264A7".into()));
    m.insert("quickbooks".into(), ("QuickBooks".into(), "receipt".into(), "#2CA01C".into()));
    m.insert("xero".into(), ("Xero".into(), "receipt".into(), "#13B5EA".into()));
    m
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestKind {
    Root,
    Continuation,
}

enum GatewayAccess {
    ServiceToken,
    CookieSession(BetterAuthUser),
    DesktopToken(AppUser),
}

async fn health_check() -> &'static str {
    "OK"
}

async fn bootstrap_schema(db: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS app_users (
            user_id TEXT PRIMARY KEY,
            email TEXT NOT NULL,
            name TEXT NOT NULL,
            tier TEXT NOT NULL DEFAULT 'free' CHECK (tier IN ('free', 'pro', 'max')),
            coupon_code TEXT,
            stripe_customer_id TEXT,
            subscription_id TEXT,
            subscription_status TEXT,
            subscription_price_id TEXT,
            subscription_current_period_end TIMESTAMPTZ,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS stripe_customer_id TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS subscription_id TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS subscription_status TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS subscription_price_id TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS subscription_current_period_end TIMESTAMPTZ;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS subscription_started_at TIMESTAMPTZ;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS subscription_ended_at TIMESTAMPTZ;
        "#,
    )
    .execute(db)
    .await?;

    // A plan an admin picked by hand. While set, Stripe events don't change
    // `tier` (they used to reset a hand-set Max to Pro on every renewal).
    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS admin_tier TEXT CHECK (admin_tier IN ('free', 'pro', 'max'));
        "#,
    )
    .execute(db)
    .await?;

    // Free months of Pro an admin gave. Kept apart from `tier` so Stripe
    // events never touch them, and read as Pro only while `free_pro_until`
    // is in the future (see APP_USER_COLUMNS), so they end on their own.
    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS free_pro_until TIMESTAMPTZ,
        ADD COLUMN IF NOT EXISTS free_pro_note TEXT;
        "#,
    )
    .execute(db)
    .await?;

    // Team models (see TEAM_MODELS): who has access, who accepted the notice,
    // and the single-use codes an owner makes in the admin dashboard. Only a
    // hash of each code is stored.
    sqlx::query(
        r#"
        ALTER TABLE app_users
        ADD COLUMN IF NOT EXISTS team_access_at TIMESTAMPTZ,
        ADD COLUMN IF NOT EXISTS team_disclosure_at TIMESTAMPTZ;
        "#,
    )
    .execute(db)
    .await?;
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS team_access_codes (
            code_hash TEXT PRIMARY KEY,
            created_by TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            expires_at TIMESTAMPTZ NOT NULL,
            redeemed_by TEXT REFERENCES app_users(user_id) ON DELETE SET NULL,
            redeemed_at TIMESTAMPTZ
        );
        "#,
    )
    .execute(db)
    .await?;

    // The web app (Better Auth) and the desktop app (Google directly) give the
    // same person different ids. Every other id a person signs in with points
    // at their one app_users row.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS app_user_aliases (
            alias_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES app_users(user_id) ON DELETE CASCADE,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    // One row per email. Fails while old duplicates are still there (see
    // cloud-src/db/migrations/2026-11-25-merge-duplicate-app-users.sql), so
    // it only warns: sign-in links by email either way.
    if let Err(err) = sqlx::query(
        r#"
        CREATE UNIQUE INDEX IF NOT EXISTS app_users_email_lower_key
        ON app_users (lower(email)) WHERE email <> '';
        "#,
    )
    .execute(db)
    .await
    {
        warn!("app_users email unique index not created (duplicate emails left?): {err}");
    }

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS gateway_requests (
            id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
            user_id TEXT NOT NULL,
            run_id TEXT NOT NULL,
            request_kind TEXT NOT NULL CHECK (request_kind IN ('root', 'continuation')),
            provider_name TEXT,
            model_id TEXT,
            prompt_tokens BIGINT,
            completion_tokens BIGINT,
            total_tokens BIGINT,
            upstream_status INT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            finished_at TIMESTAMPTZ
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS provider_name TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS model_id TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS prompt_tokens BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS completion_tokens BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS total_tokens BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS chat_id TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS project_id TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS app_version TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS os TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS request_body_size_bytes BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS response_body_size_bytes BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS request_payload JSONB;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS response_payload JSONB;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS started_at TIMESTAMPTZ;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS first_token_at TIMESTAMPTZ;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS upstream_duration_ms BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS total_duration_ms BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS estimated_cost_usd NUMERIC(12,6);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS routing_decision JSONB;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS failure_history JSONB;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS stream BOOLEAN;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS max_tokens BIGINT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS tool_count INT;
        "#,
    )
    .execute(db)
    .await?;

    // What started the run: `schedule`, `chat` or `background` (titles and
    // other helper calls). Sent by the desktop sidecar as x-zwork-trigger;
    // NULL for clients older than 0.6.1.
    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS run_trigger TEXT;
        "#,
    )
    .execute(db)
    .await?;

    // The product tier a request was billed as (zwork-auto, zwork-apex; the
    // retired zwork-flash/pro/ultra before the auto router). NULL before 0.7.
    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS model_tier TEXT;
        "#,
    )
    .execute(db)
    .await?;

    // The auto router's choice for the request (flash, vision, escalated,
    // ab-luna, ab-glm, apex): later calls of a run keep it, and free users'
    // escalations are counted from it.
    sqlx::query(
        r#"
        ALTER TABLE gateway_requests
        ADD COLUMN IF NOT EXISTS route TEXT;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_gateway_requests_chat_id ON gateway_requests(chat_id, created_at);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_gateway_requests_provider_created ON gateway_requests(provider_name, created_at);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_gateway_requests_finished_null ON gateway_requests(finished_at) WHERE finished_at IS NULL;
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS gateway_attempts (
            id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
            request_id UUID NOT NULL REFERENCES gateway_requests(id) ON DELETE CASCADE,
            provider_name TEXT NOT NULL,
            model_id TEXT NOT NULL,
            attempt_number INT NOT NULL,
            started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            finished_at TIMESTAMPTZ,
            upstream_status INT,
            error_message TEXT,
            error_detail TEXT,
            prompt_tokens BIGINT,
            completion_tokens BIGINT,
            total_tokens BIGINT,
            duration_ms BIGINT
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_gateway_attempts_request ON gateway_attempts(request_id, attempt_number);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS provider_snapshots (
            provider_name TEXT PRIMARY KEY,
            last_model_id TEXT,
            last_status INT,
            requests_limit_day BIGINT,
            requests_remaining_day BIGINT,
            requests_reset_day_seconds BIGINT,
            tokens_limit_minute BIGINT,
            tokens_remaining_minute BIGINT,
            tokens_reset_minute_seconds BIGINT,
            observed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS desktop_auth_codes (
            code TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            email TEXT NOT NULL,
            name TEXT NOT NULL,
            expires_at TIMESTAMPTZ NOT NULL,
            used_at TIMESTAMPTZ,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS desktop_access_tokens (
            token TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            last_used_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            expires_at TIMESTAMPTZ NOT NULL
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS desktop_oauth_states (
            state TEXT PRIMARY KEY,
            port INT NOT NULL,
            expires_at TIMESTAMPTZ NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_gateway_requests_user_created_at
        ON gateway_requests (user_id, created_at);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_gateway_requests_user_run_id
        ON gateway_requests (user_id, run_id);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_desktop_auth_codes_user_id
        ON desktop_auth_codes (user_id, created_at DESC);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_desktop_access_tokens_user_id
        ON desktop_access_tokens (user_id, created_at DESC);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS web_chats (
            id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
            user_id TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT 'New chat',
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS web_chat_messages (
            id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
            chat_id UUID NOT NULL REFERENCES web_chats(id) ON DELETE CASCADE,
            role TEXT NOT NULL CHECK (role IN ('user', 'assistant', 'system')),
            content TEXT NOT NULL DEFAULT '',
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_web_chats_user
        ON web_chats(user_id, updated_at DESC);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_web_chat_messages_chat
        ON web_chat_messages(chat_id, created_at);
        "#,
    )
    .execute(db)
    .await?;

    // ── Admin dashboard: sessions + audit log ──
    // The admin dashboard issues stateless HMAC-signed tokens after password
    // verification. We persist only the SHA-256 hash of each token so that we
    // can revoke individual sessions and stamp last_used_at without ever
    // storing the raw bearer.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS admin_sessions (
            token_hash TEXT PRIMARY KEY,
            email TEXT NOT NULL,
            issued_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            expires_at TIMESTAMPTZ NOT NULL,
            last_used_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            revoked_at TIMESTAMPTZ
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_admin_sessions_email_issued
        ON admin_sessions(email, issued_at DESC);
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS admin_audit_log (
            id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
            actor_email TEXT,
            action TEXT NOT NULL,
            target_user_id TEXT,
            metadata JSONB,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    sqlx::query(
        r#"
        CREATE INDEX IF NOT EXISTS idx_admin_audit_log_created_at
        ON admin_audit_log(created_at DESC);
        "#,
    )
    .execute(db)
    .await?;

    // GitHub only reports lifetime download counts; one row per day lets the
    // admin dashboard show daily downloads (see admin_insights.rs).
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS release_download_snapshots (
            day DATE PRIMARY KEY,
            installers BIGINT NOT NULL,
            updates BIGINT NOT NULL,
            update_checks BIGINT NOT NULL,
            by_platform JSONB,
            captured_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;

    log_reports::ensure_table(db).await?;
    error_reports::ensure_table(db).await?;
    rooms::ensure_tables(db).await?;

    Ok(())
}

fn read_bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?;
    let trimmed = token.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Trouble on our side (database, sign-in server) while checking who is asking.
/// Never a 401: that tells the apps the session has ended, and they sign out.
fn cannot_check_session(what: &str, error: impl std::fmt::Display) -> StatusCode {
    error!("couldn't check a session ({what}): {error}");
    StatusCode::SERVICE_UNAVAILABLE
}

async fn session_user_from_cookie(state: &AppState, headers: &HeaderMap) -> Result<Option<BetterAuthUser>, StatusCode> {
    let Some(cookie) = headers.get(header::COOKIE).and_then(|c| c.to_str().ok()).filter(|c| !c.trim().is_empty()) else {
        return Ok(None);
    };

    let response = state
        .http_client
        .get(state.auth_session_url.clone())
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .map_err(|e| cannot_check_session("sign-in server", e))?;

    if response.status().is_server_error() {
        return Err(cannot_check_session("sign-in server", response.status()));
    }
    if !response.status().is_success() {
        return Ok(None);
    }

    let body = response
        .text_capped(http_body::SMALL)
        .await
        .map_err(|e| cannot_check_session("sign-in server", e))?;
    // "null" is how the sign-in server says nobody is signed in.
    Ok(serde_json::from_str::<BetterAuthSession>(body.trim()).ok().map(|session| session.user))
}

async fn app_user_from_desktop_token(db: &PgPool, token: &str) -> Result<Option<AppUser>, StatusCode> {
    let user = sqlx::query_as::<_, AppUser>(&format!(
        r#"
        SELECT {APP_USER_COLUMNS} FROM app_users
        WHERE user_id = (
            SELECT user_id FROM desktop_access_tokens
            WHERE token = $1 AND expires_at > NOW()
        )
        "#
    ))
    .bind(token)
    .fetch_optional(db)
    .await
    .map_err(|e| cannot_check_session("database", e))?;
    if user.is_none() {
        return Ok(None);
    }

    let _ = sqlx::query(
        r#"
        UPDATE desktop_access_tokens
        SET last_used_at = NOW()
        WHERE token = $1
        "#,
    )
    .bind(token)
    .execute(db)
    .await;

    Ok(user)
}

async fn ensure_gateway_access(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<GatewayAccess, StatusCode> {
    if let Some(token) = read_bearer_token(headers) {
        if !state.gateway.bearer_token.is_empty() && token == state.gateway.bearer_token {
            return Ok(GatewayAccess::ServiceToken);
        }
        if let Some(user) = app_user_from_desktop_token(&state.db, &token).await? {
            return Ok(GatewayAccess::DesktopToken(user));
        }
    }

    if let Some(user) = session_user_from_cookie(state, headers).await? {
        return Ok(GatewayAccess::CookieSession(user));
    }

    Err(StatusCode::UNAUTHORIZED)
}

/// Background calls (chat titles) belong to a task already counted, so they
/// are never a new task against the quota or the running-task limit.
fn request_kind_from_headers(headers: &HeaderMap) -> RequestKind {
    if header_str(headers, "x-zwork-trigger").is_some_and(|t| t.eq_ignore_ascii_case("background")) {
        return RequestKind::Continuation;
    }
    match headers
        .get("x-zwork-request-kind")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("root")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "continuation" => RequestKind::Continuation,
        _ => RequestKind::Root,
    }
}

/// Clients that send a run id but no `x-zwork-request-kind` (the desktop
/// sidecar since the harness port) would otherwise have every call of a
/// multi-step run counted as a new root against the quota. A call is a
/// continuation when this user already has a request logged under the run id.
async fn infer_request_kind(
    state: &AppState,
    headers: &HeaderMap,
    user: Option<&AppUser>,
    run_id: &str,
    from_header: RequestKind,
) -> RequestKind {
    let (Some(user), RequestKind::Root) = (user, from_header) else {
        return from_header;
    };
    if headers.contains_key("x-zwork-request-kind") || header_str(headers, "x-zwork-run-id").is_none() {
        return from_header;
    }
    let seen: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM gateway_requests WHERE user_id = $1 AND run_id = $2)",
    )
    .bind(&user.user_id)
    .bind(run_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false);
    if seen {
        RequestKind::Continuation
    } else {
        RequestKind::Root
    }
}

fn run_id_from_headers(headers: &HeaderMap) -> String {
    headers
        .get("x-zwork-run-id")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string())
}

/// Every read of a person's plan goes through these columns. `tier` here
/// counts free months of Pro while they run (`plan_with_free_months` spells
/// the rule out for the tests); the stored `tier` is what they pay for or an
/// admin pinned.
const APP_USER_COLUMNS: &str = "user_id, email, name, \
     CASE WHEN tier = 'free' AND free_pro_until > NOW() THEN 'pro' ELSE tier END AS tier, coupon_code, \
     stripe_customer_id, subscription_id, subscription_status, \
     subscription_price_id, subscription_current_period_end, created_at, updated_at, \
     team_access_at IS NOT NULL AS team_access, team_disclosure_at IS NOT NULL AS team_accepted";

/// Which app_users row a sign-in belongs to.
#[derive(Debug, PartialEq)]
enum SignInMatch {
    /// This id has a row, or was linked to one before.
    Existing(String),
    /// A new id with an email we already have: the same person signing in
    /// from the other app. Link the id to that row.
    LinkTo(String),
    /// Someone new.
    New,
    /// A new id whose provider says the email isn't verified. Linking it
    /// would hand over whoever's account has that email, and a new row would
    /// claim the email for the next person who signs in with it, so neither
    /// happens.
    Unverified,
}

fn match_sign_in(
    login_id: &str,
    linked_to: Option<String>,
    id_has_row: bool,
    row_with_email: Option<String>,
    email_verified: Option<bool>,
) -> SignInMatch {
    if let Some(user_id) = linked_to {
        return SignInMatch::Existing(user_id);
    }
    if id_has_row {
        return SignInMatch::Existing(login_id.to_string());
    }
    if email_verified == Some(false) {
        return SignInMatch::Unverified;
    }
    match row_with_email {
        Some(user_id) => SignInMatch::LinkTo(user_id),
        None => SignInMatch::New,
    }
}

/// The row for a signed-in person, created on first sign-in. The web app and
/// the desktop app give one person two different ids (Better Auth's and
/// Google's), so both are matched to one row by email; before this, each app
/// made its own row and a plan set on one didn't show in the other. A new id
/// is matched by email only when its provider doesn't say the email is
/// unverified (Better Auth's email sign-up already requires verification);
/// otherwise the sign-in is refused with 403.
async fn upsert_app_user(
    state: &AppState,
    auth_user: &BetterAuthUser,
) -> Result<AppUser, StatusCode> {
    let email = auth_user.email.clone().unwrap_or_default().trim().to_string();
    let name = auth_user
        .name
        .clone()
        .unwrap_or_else(|| "zWork user".to_string());
    let db_err = |_| StatusCode::INTERNAL_SERVER_ERROR;

    // Two first sign-ins at once can both see "New"; the email index stops
    // the second insert, and the retry links it instead.
    for _attempt in 0..2 {
        let (linked_to, id_has_row, row_with_email): (Option<String>, bool, Option<String>) =
            sqlx::query_as(
                r#"
                SELECT
                    (SELECT user_id FROM app_user_aliases WHERE alias_id = $1),
                    EXISTS (SELECT 1 FROM app_users WHERE user_id = $1),
                    (SELECT user_id FROM app_users
                      WHERE $2 <> '' AND lower(email) = lower($2)
                      ORDER BY created_at LIMIT 1)
                "#,
            )
            .bind(&auth_user.id)
            .bind(&email)
            .fetch_one(&state.db)
            .await
            .map_err(db_err)?;

        let user_id = match match_sign_in(&auth_user.id, linked_to, id_has_row, row_with_email, auth_user.email_verified) {
            SignInMatch::Existing(user_id) => user_id,
            SignInMatch::Unverified => {
                warn!("sign-in refused: new id with an unverified email");
                return Err(StatusCode::FORBIDDEN);
            }
            SignInMatch::LinkTo(user_id) => {
                sqlx::query(
                    "INSERT INTO app_user_aliases (alias_id, user_id) VALUES ($1, $2) \
                     ON CONFLICT (alias_id) DO NOTHING",
                )
                .bind(&auth_user.id)
                .bind(&user_id)
                .execute(&state.db)
                .await
                .map_err(db_err)?;
                user_id
            }
            SignInMatch::New => {
                let inserted = sqlx::query_as::<_, AppUser>(&format!(
                    "INSERT INTO app_users (user_id, email, name) VALUES ($1, $2, $3) \
                     ON CONFLICT (user_id) DO NOTHING RETURNING {APP_USER_COLUMNS}"
                ))
                .bind(&auth_user.id)
                .bind(&email)
                .bind(&name)
                .fetch_optional(&state.db)
                .await;
                match inserted {
                    Ok(Some(user)) => return Ok(user),
                    // Lost a race (same id or same email): look again.
                    Ok(None) => continue,
                    Err(sqlx::Error::Database(e)) if e.is_unique_violation() => continue,
                    Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
                }
            }
        };

        // Keep the name and email fresh, unless the new email is another
        // person's row.
        return sqlx::query_as::<_, AppUser>(&format!(
            r#"
            UPDATE app_users
            SET name = $3,
                email = CASE
                    WHEN $2 <> '' AND NOT EXISTS (
                        SELECT 1 FROM app_users o
                        WHERE lower(o.email) = lower($2) AND o.user_id <> $1
                    ) THEN $2
                    ELSE email
                END,
                updated_at = NOW()
            WHERE user_id = $1
            RETURNING {APP_USER_COLUMNS}
            "#
        ))
        .bind(&user_id)
        .bind(&email)
        .bind(&name)
        .fetch_one(&state.db)
        .await
        .map_err(db_err);
    }
    Err(StatusCode::INTERNAL_SERVER_ERROR)
}

fn is_owner_email(state: &AppState, email: &str) -> bool {
    let email = email.trim().to_ascii_lowercase();
    !email.is_empty() && state.owner_emails.iter().any(|item| item == &email)
}

async fn resolve_app_user(
    state: &AppState,
    access: GatewayAccess,
) -> Result<Option<AppUser>, StatusCode> {
    match access {
        GatewayAccess::ServiceToken => Ok(None),
        GatewayAccess::CookieSession(user) => upsert_app_user(state, &user).await.map(Some),
        GatewayAccess::DesktopToken(user) => Ok(Some(user)),
    }
}

async fn ensure_owner_or_service(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<AppUser>, StatusCode> {
    let (_actor_email, user) = ensure_owner_or_service_with_actor(state, headers).await?;
    Ok(user)
}

/// Like `ensure_owner_or_service` but also returns the actor email (from the
/// admin token if present, otherwise the owner user's email) so handlers can
/// write accurate audit-log entries.
async fn ensure_owner_or_service_with_actor(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(Option<String>, Option<AppUser>), StatusCode> {
    // First check for an HMAC-signed admin token (from password auth).
    // verify_admin_token returns Ok(None) for non-admin-shaped tokens so we
    // fall through to gateway/owner auth; Ok(Some(email)) means a valid admin
    // session; Err means admin-shaped but invalid (bad sig / expired / revoked).
    if let Some(raw) = read_bearer_token(headers) {
        if raw.starts_with(ADMIN_TOKEN_PREFIX) {
            match verify_admin_token(state, &raw).await? {
                Some(email) => return Ok((Some(email), None)),
                None => {}
            }
        }
    }

    let access = ensure_gateway_access(state, headers).await?;
    match access {
        GatewayAccess::ServiceToken => Ok((None, None)),
        other => {
            let user = resolve_app_user(state, other)
                .await?
                .ok_or(StatusCode::UNAUTHORIZED)?;
            if is_owner_email(state, &user.email) {
                Ok((Some(user.email.clone()), Some(user)))
            } else {
                Err(StatusCode::FORBIDDEN)
            }
        }
    }
}

async fn mint_desktop_access_token(
    state: &AppState,
    user: &AppUser,
) -> Result<DesktopAuthExchangeResponse, StatusCode> {
    let token = format!("zw_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let expires_at = Utc::now() + Duration::days(30);

    sqlx::query(
        r#"
        INSERT INTO desktop_access_tokens (token, user_id, expires_at)
        VALUES ($1, $2, $3)
        "#,
    )
    .bind(&token)
    .bind(&user.user_id)
    .bind(expires_at)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(DesktopAuthExchangeResponse {
        token,
        user: user.clone(),
    })
}

fn better_auth_cookie_from_headers(headers: &reqwest::header::HeaderMap) -> String {
    headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| value.split(';').next())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

async fn better_auth_sign_in_email(
    state: &AppState,
    email: &str,
    password: &str,
) -> Result<BetterAuthUser, (StatusCode, String)> {
    let response = state
        .http_client
        .post(auth_endpoint_url(
            &state.auth_internal_base,
            "sign-in/email",
        ))
        .json(&serde_json::json!({
            "email": email,
            "password": password,
            "rememberMe": true
        }))
        .send()
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "auth_service_unreachable".to_string(),
            )
        })?;

    if !response.status().is_success() {
        let status =
            StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let body = response.error_text().await;
        return Err((status, body));
    }

    let cookie = better_auth_cookie_from_headers(response.headers());
    if cookie.is_empty() {
        return Err((StatusCode::BAD_GATEWAY, "missing_auth_cookie".to_string()));
    }

    let session_response = state
        .http_client
        .get(state.auth_session_url.clone())
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "auth_session_lookup_failed".to_string(),
            )
        })?;

    if !session_response.status().is_success() {
        let status = StatusCode::from_u16(session_response.status().as_u16())
            .unwrap_or(StatusCode::BAD_GATEWAY);
        let body = session_response.error_text().await;
        return Err((status, body));
    }

    let body = session_response.text_capped(http_body::SMALL).await.unwrap_or_default();
    let session = serde_json::from_str::<BetterAuthSession>(&body).map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "invalid_auth_session_payload".to_string(),
        )
    })?;
    Ok(session.user)
}

async fn better_auth_sign_up_email(
    state: &AppState,
    name: &str,
    email: &str,
    password: &str,
    callback_url: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    let mut payload = serde_json::json!({
        "name": name,
        "email": email,
        "password": password,
    });
    if let Some(callback_url) = callback_url.filter(|value| !value.trim().is_empty()) {
        payload["callbackURL"] = Value::String(callback_url.to_string());
    }

    let response = state
        .http_client
        .post(auth_endpoint_url(
            &state.auth_internal_base,
            "sign-up/email",
        ))
        .json(&payload)
        .send()
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "auth_service_unreachable".to_string(),
            )
        })?;

    if response.status().is_success() {
        Ok(())
    } else {
        let status =
            StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let body = response.error_text().await;
        Err((status, body))
    }
}

/// A user's API-spend allowance, in USD.
struct UsageLimits {
    five_hour_usd: f64,
    weekly_usd: f64,
}

/// Free users active this week, who share the weekly pool. Team-only traffic
/// (route `team`, $0, outside quota) doesn't make someone a pool user.
const ACTIVE_FREE_USERS_SQL: &str = r#"
    SELECT COUNT(DISTINCT gr.user_id)
    FROM gateway_requests gr
    JOIN app_users au ON au.user_id = gr.user_id
    WHERE au.tier = 'free'
      AND (au.free_pro_until IS NULL OR au.free_pro_until <= NOW())
      AND gr.created_at >= NOW() - INTERVAL '7 days'
      AND gr.route IS DISTINCT FROM 'team'
    "#;

/// Counting them reads the whole week's log. Asked for every message, that kept
/// 200 people waiting 20 seconds once the log had a million rows.
static ACTIVE_FREE_USERS: Remembered = Remembered::const_new(None);

type Remembered = tokio::sync::Mutex<Option<(std::time::Instant, i64)>>;

/// `count`'s answer, asked for again once it's older than `max_age`. One caller
/// asks and the rest wait for that answer; a failed count keeps the last one.
async fn remembered(
    slot: &Remembered,
    max_age: std::time::Duration,
    count: impl std::future::Future<Output = Result<i64, sqlx::Error>>,
) -> Option<i64> {
    let mut last = slot.lock().await;
    if !last.is_some_and(|(at, _)| at.elapsed() < max_age) {
        if let Ok(now) = count.await {
            *last = Some((std::time::Instant::now(), now));
        }
    }
    last.map(|(_, n)| n)
}

/// Pro and Max get a fixed weekly budget. Free users split one weekly pool
/// evenly across the free users active this week, clamped to a floor (so a
/// busy week still leaves room for some work) and a ceiling (so a quiet week
/// doesn't hand one user the whole pool). A 5-hour window allows a share of
/// the week.
async fn resolve_usage_limits(state: &AppState, plan: &str) -> UsageLimits {
    let g = &state.gateway;
    let weekly_usd = match plan {
        "pro" => g.pro_weekly_usd,
        "max" => g.max_weekly_usd,
        _ => {
            let active_free = remembered(&ACTIVE_FREE_USERS, std::time::Duration::from_secs(300), async {
                sqlx::query_scalar(ACTIVE_FREE_USERS_SQL).fetch_one(&state.db).await
            })
            .await
            .unwrap_or(1)
            .max(1);
            (g.free_pool_weekly_usd / active_free as f64)
                .clamp(g.free_user_weekly_min_usd, g.free_user_weekly_max_usd)
        }
    };
    UsageLimits { five_hour_usd: weekly_usd * g.five_hour_share, weekly_usd }
}

/// Dollars a user spent in the last `hours`. A free user's escalated runs (and
/// the Pro messages before the auto router) come out of their separate
/// allowance, not the shared pool, so they're left out.
async fn spent_usd(state: &AppState, user_id: &str, plan: &str, hours: i64) -> Result<f64, StatusCode> {
    sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(estimated_cost_usd), 0)::float8
        FROM gateway_requests
        WHERE user_id = $1
          AND created_at >= NOW() - make_interval(hours => $2::int)
          AND NOT ($3 AND (COALESCE(route, '') = 'escalated' OR COALESCE(model_tier, '') = 'zwork-pro'))
        "#,
    )
    .bind(user_id)
    .bind(hours as i32)
    .bind(plan_rank(plan) == 0)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// When a user over a window's budget is back under it, assuming no more use:
/// the moment enough of their oldest spend in the window ages out. None when
/// already under.
async fn back_under_at(state: &AppState, user_id: &str, plan: &str, hours: i64, limit_usd: f64) -> Option<DateTime<Utc>> {
    sqlx::query_scalar(
        r#"
        SELECT created_at + make_interval(hours => $2::int)
        FROM (
            SELECT created_at,
                   SUM(estimated_cost_usd) OVER (ORDER BY created_at, id) AS cum,
                   SUM(estimated_cost_usd) OVER () AS total
            FROM gateway_requests
            WHERE user_id = $1
              AND created_at >= NOW() - make_interval(hours => $2::int)
              AND NOT ($3 AND (COALESCE(route, '') = 'escalated' OR COALESCE(model_tier, '') = 'zwork-pro'))
        ) w
        WHERE total >= $4 AND total - cum < $4
        ORDER BY created_at
        LIMIT 1
        "#,
    )
    .bind(user_id)
    .bind(hours as i32)
    .bind(plan_rank(plan) == 0)
    .bind(limit_usd)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
}

/// Gate a request on plan access and spend. Usage is metered in dollars of
/// upstream cost, so a model's weight is exactly what it costs: a Sol message
/// uses about thirty Flash messages' worth. Roots are refused once a window's
/// budget is spent; continuations of a run already under way get headroom
/// (`continuation_headroom`) so a task isn't cut off mid-step, which still
/// stops a runaway loop.
async fn enforce_usage(
    state: &AppState,
    user: &AppUser,
    tier: &HostedTier,
    kind: RequestKind,
) -> Result<(), (StatusCode, String)> {
    let deny = |code: &str| (StatusCode::TOO_MANY_REQUESTS, code.to_string());
    let internal = |_: StatusCode| (StatusCode::INTERNAL_SERVER_ERROR, "gateway_rate_limit_failed".to_string());
    let is_root = matches!(kind, RequestKind::Root);

    if plan_rank(&user.tier) < plan_rank(tier.plan) {
        let code = if tier.plan == "max" { "model_requires_max_tier" } else { "model_requires_pro_tier" };
        return Err((StatusCode::FORBIDDEN, code.to_string()));
    }

    let limits = resolve_usage_limits(state, &user.tier).await;
    let headroom = if is_root { 1.0 } else { state.gateway.continuation_headroom };
    // `zwork-free` only reaches the $0 free models (`route_models`), so the
    // spend windows don't apply; its own daily cap is in `zwork_free_gate`.
    if tier.alias == "zwork-free" {
        return if is_root { enforce_concurrent_runs(state, user).await } else { Ok(()) };
    }
    let spent_5h = spent_usd(state, &user.user_id, &user.tier, 5).await.map_err(internal)?;
    let spent_7d = spent_usd(state, &user.user_id, &user.tier, 24 * 7).await.map_err(internal)?;
    if spent_5h >= limits.five_hour_usd * headroom || spent_7d >= limits.weekly_usd * headroom {
        return Err(deny("root_request_quota_exceeded"));
    }

    if !is_root {
        return Ok(());
    }
    enforce_concurrent_runs(state, user).await
}

/// Caps how many root runs one user can have open at once. Team calls run this
/// too (they skip quota), so one looping user can't drain the shared NVIDIA limit.
async fn enforce_concurrent_runs(state: &AppState, user: &AppUser) -> Result<(), (StatusCode, String)> {
    let deny = |code: &str| (StatusCode::TOO_MANY_REQUESTS, code.to_string());
    let internal = |_: StatusCode| (StatusCode::INTERNAL_SERVER_ERROR, "gateway_rate_limit_failed".to_string());
    let active_roots: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(DISTINCT run_id)
        FROM gateway_requests
        WHERE user_id = $1
          AND request_kind = 'root'
          AND finished_at IS NULL
          AND created_at >= NOW() - INTERVAL '30 minutes'
        "#,
    )
    .bind(&user.user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| internal(StatusCode::INTERNAL_SERVER_ERROR))?;
    let concurrent_limit = match user.tier.as_str() {
        "pro" => state.gateway.pro_max_concurrent_roots,
        "max" => state.gateway.max_max_concurrent_roots,
        _ => state.gateway.max_concurrent_roots,
    };
    if active_roots >= concurrent_limit {
        return Err(deny("too_many_active_runs"));
    }
    Ok(())
}

/// Spend expressed in usage units (one unit ≈ one typical Flash message), the
/// number the app shows on its usage bars.
fn usd_to_units(state: &AppState, usd: f64) -> i64 {
    (usd / state.gateway.usage_unit_usd.max(1e-6)).round() as i64
}

async fn mark_gateway_request_upstream(
    state: &AppState,
    request_id: Uuid,
    provider_name: &str,
    model_id: &str,
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    total_tokens: Option<i64>,
    first_token_at: Option<chrono::DateTime<chrono::Utc>>,
    upstream_duration_ms: Option<i64>,
    estimated_cost_usd: Option<f64>,
    routing_decision: Option<Value>,
    failure_history: Option<Value>,
) {
    let _ = sqlx::query(
        r#"
        UPDATE gateway_requests
        SET provider_name = $2,
            model_id = $3,
            prompt_tokens = $4,
            completion_tokens = $5,
            total_tokens = $6,
            first_token_at = COALESCE($7, first_token_at),
            upstream_duration_ms = COALESCE($8, upstream_duration_ms),
            estimated_cost_usd = $9,
            routing_decision = $10,
            failure_history = $11
        WHERE id = $1
        "#,
    )
    .bind(request_id)
    .bind(provider_name)
    .bind(model_id)
    .bind(prompt_tokens)
    .bind(completion_tokens)
    .bind(total_tokens)
    .bind(first_token_at)
    .bind(upstream_duration_ms)
    .bind(estimated_cost_usd)
    .bind(routing_decision)
    .bind(failure_history)
    .execute(&state.db)
    .await;
}

fn parse_i64_header(headers: &HeaderMap, name: &str) -> Option<i64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<i64>().ok())
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Replace base64 image data URLs with a placeholder so request/response payloads
/// can be stored without bloating the database.
fn redact_image_data(value: &Value) -> Value {
    match value {
        Value::String(s) => {
            if s.starts_with("data:image/") && s.contains(";base64,") {
                Value::String("[image data redacted]".to_string())
            } else {
                Value::String(s.clone())
            }
        }
        Value::Array(arr) => Value::Array(arr.iter().map(redact_image_data).collect()),
        Value::Object(obj) => Value::Object(
            obj.iter()
                .map(|(k, v)| {
                    let v = if k == "b64_json" { Value::String("[image data redacted]".to_string()) } else { redact_image_data(v) };
                    (k.clone(), v)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Cost of a request in USD from token counts, used when OpenRouter's billed
/// `usage.cost` is missing. Prices are per 1M tokens (input / output) at the
/// cheapest provider, matching `:floor` routing. Cached input is billed lower
/// upstream, so this errs high, which is the safe direction for limits.
fn estimate_cost(model: &str, input: Option<i64>, output: Option<i64>) -> Option<f64> {
    let (input_price_1m, output_price_1m): (f64, f64) = match model.trim_end_matches(":floor") {
        "openai/gpt-6-luna" => (0.05, 0.25),
        "z-ai/glm-5.3-flash" => (0.075, 0.25),
        "deepseek/deepseek-v4.1-flash" => (0.0348, 0.1392),
        "deepseek/deepseek-v4.1-flash-1017" => (0.15, 0.6),
        "deepseek/deepseek-v4.1-flash-1214" => (0.034, 0.46),
        "xiaomi/mimo-v2.6-pro" => (0.435, 0.87),
        "z-ai/glm-5.3" => (0.5625, 2.5),
        "google/gemini-3.8-flash" => (0.375, 1.875),
        "openai/gpt-6.2-sol" => (1.0, 5.0),
        // Counted, at $0.
        m if m.ends_with(":free") => (0.0, 0.0),
        _ => return None,
    };
    match (input, output) {
        (Some(i), Some(o)) => Some((i as f64 * input_price_1m + o as f64 * output_price_1m) / 1_000_000.0),
        _ => None,
    }
}

/// The USD cost OpenRouter billed, reported in `usage.cost` when the request
/// sets `usage: {include: true}`.
fn usage_cost(body_json: &Value) -> Option<f64> {
    body_json.pointer("/usage/cost").and_then(|v| v.as_f64())
}

fn parse_usage_counts(body_json: &Value) -> (Option<i64>, Option<i64>, Option<i64>) {
    let usage = body_json.get("usage").and_then(|value| value.as_object());
    let prompt = usage
        .and_then(|usage| usage.get("input_tokens"))
        .or_else(|| usage.and_then(|u| u.get("prompt_tokens")))
        .and_then(|value| value.as_i64());
    let completion = usage
        .and_then(|usage| usage.get("output_tokens"))
        .or_else(|| usage.and_then(|u| u.get("completion_tokens")))
        .and_then(|value| value.as_i64());
    let total = usage
        .and_then(|usage| usage.get("total_tokens"))
        .and_then(|value| value.as_i64())
        .or_else(|| match (prompt, completion) {
            (Some(p), Some(c)) => Some(p + c),
            _ => None,
        });
    (prompt, completion, total)
}

/// What an upstream response used, gathered while it streams.
#[derive(Debug, Default)]
struct StreamUsage {
    /// The whole response, kept only when it isn't passed through.
    bytes: Vec<u8>,
    first_byte_at: Option<DateTime<Utc>>,
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    total_tokens: Option<i64>,
    cost_usd: Option<f64>,
}

/// Fold one SSE line's usage into `usage`. Handles OpenAI chunks (`usage` on
/// the final chunk) and Anthropic events (`message.usage` on message_start,
/// `usage` on message_delta); OpenRouter adds `cost` to either.
fn absorb_sse_usage(line: &str, usage: &mut StreamUsage) {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else { return };
    if data == "[DONE]" {
        return;
    }
    let Ok(json) = serde_json::from_str::<Value>(data) else { return };
    for u in [json.get("usage"), json.pointer("/message/usage")].into_iter().flatten() {
        let int = |k: &str| u.get(k).and_then(|v| v.as_i64());
        if let Some(v) = int("prompt_tokens").or_else(|| int("input_tokens")).filter(|v| *v > 0) {
            usage.prompt_tokens = Some(v);
        }
        if let Some(v) = int("completion_tokens").or_else(|| int("output_tokens")) {
            usage.completion_tokens = Some(v);
        }
        if let Some(v) = u.get("cost").and_then(|v| v.as_f64()) {
            usage.cost_usd = Some(v);
        }
    }
}

/// Read an upstream response, scanning SSE lines for usage. With `passthrough`
/// the bytes go to the returned body as they arrive (real streaming);
/// otherwise they're buffered into `StreamUsage::bytes`. The receiver resolves
/// when the upstream ends or the client hangs up.
fn stream_with_usage(
    stream: impl futures::Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
    passthrough: bool,
) -> (Option<axum::body::Body>, tokio::sync::oneshot::Receiver<StreamUsage>) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (body_tx, body_rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(32);

    tokio::spawn(async move {
        use futures::StreamExt;
        let mut usage = StreamUsage::default();
        let mut pending: Vec<u8> = Vec::new();
        let mut stream = Box::pin(stream);
        while let Some(chunk) = stream.next().await {
            if let Ok(ref bytes) = chunk {
                usage.first_byte_at.get_or_insert_with(Utc::now);
                // Lines can straddle chunks; only parse complete ones.
                pending.extend_from_slice(bytes);
                while let Some(end) = pending.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = pending.drain(..=end).collect();
                    absorb_sse_usage(String::from_utf8_lossy(&line).trim_end(), &mut usage);
                }
                if !passthrough {
                    usage.bytes.extend_from_slice(bytes);
                }
            }
            if passthrough {
                let chunk = chunk.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e));
                if body_tx.send(chunk).await.is_err() {
                    break;
                }
            } else if chunk.is_err() {
                break;
            }
        }
        absorb_sse_usage(String::from_utf8_lossy(&pending).trim_end(), &mut usage);
        usage.total_tokens = match (usage.prompt_tokens, usage.completion_tokens) {
            (Some(i), Some(o)) => Some(i + o),
            _ => None,
        };
        let _ = tx.send(usage);
    });

    let body = passthrough.then(|| {
        axum::body::Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(body_rx))
    });
    (body, rx)
}

fn wrap_json_completion_as_sse(body_json: &Value) -> Option<Vec<u8>> {
    let choices = body_json.get("choices")?.as_array()?;
    let first = choices.first()?;
    let finish_reason = first
        .get("finish_reason")
        .cloned()
        .unwrap_or(Value::String("stop".to_string()));
    let message = first.get("message")?.as_object()?;
    let mut delta = serde_json::Map::new();

    if let Some(content) = message.get("content").cloned() {
        delta.insert("content".to_string(), content);
    }

    if let Some(reasoning_content) = message.get("reasoning_content").cloned() {
        delta.insert("reasoning_content".to_string(), reasoning_content);
    }

    if let Some(tool_calls) = message.get("tool_calls").cloned() {
        delta.insert("tool_calls".to_string(), tool_calls);
    }

    let event = serde_json::json!({
        "id": body_json.get("id").cloned().unwrap_or(Value::Null),
        "object": "chat.completion.chunk",
        "created": body_json.get("created").cloned().unwrap_or(Value::Null),
        "model": body_json.get("model").cloned().unwrap_or(Value::Null),
        "choices": [{
            "index": 0,
            "delta": Value::Object(delta),
            "finish_reason": finish_reason,
        }]
    });

    let payload = format!("data: {}\n\ndata: [DONE]\n\n", event);
    Some(payload.into_bytes())
}

async fn upsert_provider_snapshot(
    state: &AppState,
    provider_name: &str,
    model_id: &str,
    status: i32,
    headers: &HeaderMap,
) {
    let _ = sqlx::query(
        r#"
        INSERT INTO provider_snapshots (
            provider_name,
            last_model_id,
            last_status,
            requests_limit_day,
            requests_remaining_day,
            requests_reset_day_seconds,
            tokens_limit_minute,
            tokens_remaining_minute,
            tokens_reset_minute_seconds,
            observed_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, NOW())
        ON CONFLICT (provider_name)
        DO UPDATE SET
            last_model_id = EXCLUDED.last_model_id,
            last_status = EXCLUDED.last_status,
            requests_limit_day = EXCLUDED.requests_limit_day,
            requests_remaining_day = EXCLUDED.requests_remaining_day,
            requests_reset_day_seconds = EXCLUDED.requests_reset_day_seconds,
            tokens_limit_minute = EXCLUDED.tokens_limit_minute,
            tokens_remaining_minute = EXCLUDED.tokens_remaining_minute,
            tokens_reset_minute_seconds = EXCLUDED.tokens_reset_minute_seconds,
            observed_at = NOW()
        "#,
    )
    .bind(provider_name)
    .bind(model_id)
    .bind(status)
    .bind(parse_i64_header(headers, "x-ratelimit-limit-requests-day"))
    .bind(parse_i64_header(
        headers,
        "x-ratelimit-remaining-requests-day",
    ))
    .bind(parse_i64_header(headers, "x-ratelimit-reset-requests-day"))
    .bind(parse_i64_header(headers, "x-ratelimit-limit-tokens-minute"))
    .bind(parse_i64_header(
        headers,
        "x-ratelimit-remaining-tokens-minute",
    ))
    .bind(parse_i64_header(headers, "x-ratelimit-reset-tokens-minute"))
    .execute(&state.db)
    .await;
}

#[derive(Debug, Default)]
struct GatewayRequestMeta {
    chat_id: Option<String>,
    project_id: Option<String>,
    app_version: Option<String>,
    os: Option<String>,
    request_payload: Option<Value>,
    request_body_size_bytes: Option<i64>,
    stream: Option<bool>,
    max_tokens: Option<i64>,
    tool_count: Option<i32>,
    run_trigger: Option<String>,
    /// Product tier the request was billed as (zwork-auto, zwork-apex).
    model_tier: Option<String>,
    /// The auto router's choice (see `Route`).
    route: Option<String>,
}

async fn insert_gateway_request(
    state: &AppState,
    user_id: &str,
    run_id: &str,
    request_kind: RequestKind,
    meta: &GatewayRequestMeta,
) -> Result<Uuid, StatusCode> {
    let kind = match request_kind {
        RequestKind::Root => "root",
        RequestKind::Continuation => "continuation",
    };

    sqlx::query_scalar(
        r#"
        INSERT INTO gateway_requests (
            user_id, run_id, request_kind,
            chat_id, project_id, app_version, os,
            request_payload, request_body_size_bytes,
            stream, max_tokens, tool_count, run_trigger, model_tier, route,
            started_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, NOW())
        RETURNING id
        "#,
    )
    .bind(user_id)
    .bind(run_id)
    .bind(kind)
    .bind(&meta.chat_id)
    .bind(&meta.project_id)
    .bind(&meta.app_version)
    .bind(&meta.os)
    .bind(&meta.request_payload)
    .bind(meta.request_body_size_bytes)
    .bind(meta.stream)
    .bind(meta.max_tokens)
    .bind(meta.tool_count)
    .bind(&meta.run_trigger)
    .bind(&meta.model_tier)
    .bind(&meta.route)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn finish_gateway_request(
    state: &AppState,
    request_id: Uuid,
    status: Option<i32>,
    response_payload: Option<Value>,
    response_body_size_bytes: Option<i64>,
    total_duration_ms: Option<i64>,
) {
    let _ = sqlx::query(
        r#"
        UPDATE gateway_requests
        SET upstream_status = $2,
            finished_at = NOW(),
            response_payload = COALESCE($3, response_payload),
            response_body_size_bytes = COALESCE($4, response_body_size_bytes),
            total_duration_ms = COALESCE($5, total_duration_ms)
        WHERE id = $1
        "#,
    )
    .bind(request_id)
    .bind(status)
    .bind(response_payload)
    .bind(response_body_size_bytes)
    .bind(total_duration_ms)
    .execute(&state.db)
    .await;
}

async fn insert_gateway_attempt(
    state: &AppState,
    request_id: Uuid,
    attempt_number: i32,
    provider_name: &str,
    model_id: &str,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        r#"
        INSERT INTO gateway_attempts (request_id, attempt_number, provider_name, model_id, started_at)
        VALUES ($1, $2, $3, $4, NOW())
        RETURNING id
        "#,
    )
    .bind(request_id)
    .bind(attempt_number)
    .bind(provider_name)
    .bind(model_id)
    .fetch_one(&state.db)
    .await
}

async fn finish_gateway_attempt(
    state: &AppState,
    attempt_id: Uuid,
    status: Option<i32>,
    error_message: Option<&str>,
    error_detail: Option<&str>,
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    total_tokens: Option<i64>,
    duration_ms: Option<i64>,
) {
    let _ = sqlx::query(
        r#"
        UPDATE gateway_attempts
        SET finished_at = NOW(),
            upstream_status = $2,
            error_message = $3,
            error_detail = $4,
            prompt_tokens = $5,
            completion_tokens = $6,
            total_tokens = $7,
            duration_ms = $8
        WHERE id = $1
        "#,
    )
    .bind(attempt_id)
    .bind(status)
    .bind(error_message)
    .bind(error_detail)
    .bind(prompt_tokens)
    .bind(completion_tokens)
    .bind(total_tokens)
    .bind(duration_ms)
    .execute(&state.db)
    .await;
}

async fn ingest_telemetry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<TelemetryPayload>,
) -> impl IntoResponse {
    if ensure_gateway_access(&state, &headers).await.is_err() {
        return (StatusCode::UNAUTHORIZED, "Telemetry auth required").into_response();
    }

    if state.posthog_key.trim().is_empty() {
        return (StatusCode::ACCEPTED, "Telemetry disabled").into_response();
    }

    let posthog_url = format!("{}/capture/", state.posthog_host.trim_end_matches('/'));
    let posthog_payload = serde_json::json!({
        "api_key": state.posthog_key,
        "event": payload.event,
        "properties": payload.properties,
        "distinct_id": payload.session_id.unwrap_or_else(|| "anonymous".to_string()),
        // Clients send epoch ms; PostHog's capture API wants ISO 8601.
        "timestamp": chrono::DateTime::from_timestamp_millis(payload.ts).map(|t| t.to_rfc3339()),
    });

    match state
        .posthog_client
        .post(posthog_url)
        .json(&posthog_payload)
        .send()
        .await
    {
        Ok(_) => (StatusCode::OK, "Telemetry tracked").into_response(),
        Err(e) => {
            error!("Failed to track telemetry: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to track telemetry",
            )
                .into_response()
        }
    }
}

async fn ai_proxy(
    State(state): State<AppState>,
    req: Request<axum::body::Body>,
) -> Result<Response<axum::body::Body>, (StatusCode, String)> {
    if !state.features.hosted_gateway {
        return Err((StatusCode::NOT_FOUND, "hosted_gateway_disabled".to_string()));
    }

    let started_at = Utc::now();
    let headers = req.headers().clone();
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|status| (status, "gateway_access_denied".to_string()))?;
    let run_id = run_id_from_headers(&headers);
    let request_kind = request_kind_from_headers(&headers);
    let app_user = resolve_app_user(&state, access)
        .await
        .map_err(|status| (status, "gateway_user_resolution_failed".to_string()))?;
    let request_kind =
        infer_request_kind(&state, &headers, app_user.as_ref(), &run_id, request_kind).await;

    let Some(provider) = state
        .gateway
        .providers
        .iter()
        .find(|p| p.protocol == GatewayProtocol::OpenAi)
        .cloned()
    else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "hosted_gateway_not_configured".to_string(),
        ));
    };
    let body_bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024 * 10)
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "request_body_too_large".to_string(),
            )
        })?;
    let body_json: Value = serde_json::from_slice(&body_bytes)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid_chat_payload".to_string()))?;

    let requested_model = body_json
        .get("model")
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_string();
    // Team models skip the plan and allowance checks (they cost nothing) but
    // only reach NVIDIA for accounts `team_gate` lets through.
    let team = team_candidates(&requested_model);
    let tier = match team {
        Some(_) => &TEAM_TIER,
        None => hosted_tier(&requested_model).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                format!("unsupported_model: {requested_model}"),
            )
        })?,
    };
    if tier.alias == "zwork-free" {
        zwork_free_gate(&state, app_user.as_ref(), &body_json).await?;
    }
    match &app_user {
        _ if team.is_some() => {
            team_gate(!state.gateway.nvidia_api_key.is_empty(), app_user.as_ref())?;
            // Quota and spend don't apply to team calls, the concurrent-runs cap does.
            if let (Some(user), RequestKind::Root) = (&app_user, request_kind) {
                enforce_concurrent_runs(&state, user).await?;
            }
        }
        Some(user) => enforce_usage(&state, user, tier, request_kind).await?,
        None if plan_rank(tier.plan) > 0 => {
            return Err((StatusCode::FORBIDDEN, "model_requires_pro_tier".to_string()));
        }
        None => {}
    }
    let (route, route_reason, candidates, provider) = match team.clone() {
        Some(models) => ("team", serde_json::json!({ "reason": "team" }), models, nvidia_provider(&state.gateway, &provider)),
        None => {
            let (route, why) =
                choose_route(&state, tier, app_user.as_ref(), &run_id, request_kind, &body_json).await;
            (route.as_str(), why, route_models(&state.gateway.free_model_list, route, tier), provider)
        }
    };

    let request_payload = redact_image_data(&body_json);
    let wants_stream = body_json.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let meta = GatewayRequestMeta {
        chat_id: header_str(&headers, "x-zwork-chat-id"),
        project_id: header_str(&headers, "x-zwork-project-id"),
        app_version: header_str(&headers, "x-zwork-app-version"),
        os: header_str(&headers, "x-zwork-os"),
        request_payload: Some(request_payload),
        request_body_size_bytes: Some(body_bytes.len() as i64),
        stream: Some(wants_stream),
        max_tokens: body_json.get("max_tokens").and_then(|v| v.as_i64()),
        tool_count: body_json
            .get("tools")
            .and_then(|v| v.as_array())
            .map(|a| a.len() as i32),
        run_trigger: header_str(&headers, "x-zwork-trigger"),
        model_tier: Some(tier.alias.to_string()),
        route: Some(route.to_string()),
    };

    let request_id = if let Some(user) = &app_user {
        Some(
            insert_gateway_request(&state, &user.user_id, &run_id, request_kind, &meta)
                .await
                .map_err(|_| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "gateway_request_log_failed".to_string(),
                    )
                })?,
        )
    } else {
        None
    };

    let routing_decision = serde_json::json!({
        "requested_model": requested_model,
        "tier": tier.alias,
        "route": route,
        "why": route_reason,
        "candidates": candidates,
    });
    let mut failures: Vec<String> = Vec::new();
    let cache_session = cache_session_id(&headers, &run_id);

    for (attempt_index, model_name) in candidates.iter().enumerate() {
        let model_name = model_name.as_str();
        let attempt_number = attempt_index as i32 + 1;
        let attempt_started = Utc::now();
        if let Some(skip) = free_skip(model_name) {
            failures.push(skip);
            continue;
        }
        let mut attempt_body = body_json.clone();
        prepare_upstream_body(&mut attempt_body, model_name, &cache_session);
        if team.is_some() {
            strip_openrouter_fields(&mut attempt_body);
        }
        if wants_stream {
            if let Some(obj) = attempt_body.as_object_mut() {
                obj.insert("stream_options".to_string(), serde_json::json!({ "include_usage": true }));
            }
        }

        let endpoint = format!("{}/chat/completions", provider.base_url.trim_end_matches('/'));
        let resp = state
            .http_client
            .post(endpoint)
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", provider.api_key))
            // OpenRouter attribution (app ranking on its dashboard).
            .header("X-Title", "zWork Router")
            .header("HTTP-Referer", "https://tryzwork.app")
            .json(&attempt_body)
            .send()
            .await;

        let failure = match resp {
            Err(e) => Some((None, "unreachable", format!("{}:{} unreachable: {}", provider.name, model_name, e))),
            Ok(resp) if !resp.status().is_success() => {
                let status = resp.status();
                let reset = resp.headers().get("x-ratelimit-reset").and_then(|v| v.to_str().ok()).map(str::to_string);
                let text = resp.error_text().await;
                note_free_failure(model_name, status, reset.as_deref(), &text);
                let detail = text.chars().take(500).collect::<String>();
                Some((Some(status.as_u16() as i32), "upstream_error", format!("{}:{} {} {}", provider.name, model_name, status.as_u16(), detail)))
            }
            Ok(resp) => {
                let status = resp.status();
                let upstream_headers = resp.headers().clone();
                let attempt_id = match request_id {
                    Some(req_id) => insert_gateway_attempt(&state, req_id, attempt_number, &provider.name, model_name).await.ok(),
                    None => None,
                };
                let (passthrough, usage_rx) = stream_with_usage(resp.bytes_stream(), wants_stream);

                // Book the request once the upstream finishes: tokens, the
                // cost OpenRouter billed (or an estimate) and timings.
                let record = {
                    let state = state.clone();
                    let provider_name = provider.name.clone();
                    let model_name = model_name.to_string();
                    let routing = routing_decision.clone();
                    let failure_json = Value::Array(failures.iter().cloned().map(Value::String).collect());
                    async move {
                        let usage = usage_rx.await.unwrap_or_default();
                        let finished = Utc::now();
                        let body_json: Option<Value> = serde_json::from_slice(&usage.bytes).ok();
                        let (mut prompt, mut completion, mut total, mut cost) =
                            (usage.prompt_tokens, usage.completion_tokens, usage.total_tokens, usage.cost_usd);
                        if let Some(json) = &body_json {
                            let (p, c, t) = parse_usage_counts(json);
                            prompt = prompt.or(p);
                            completion = completion.or(c);
                            total = total.or(t);
                            cost = cost.or_else(|| usage_cost(json));
                        }
                        // NVIDIA's API is free; never price it as the OpenRouter model of the same name.
                        let cost = if provider_name == "NVIDIA" { Some(0.0) } else { cost.or_else(|| estimate_cost(&model_name, prompt, completion)) };
                        if let Some(req_id) = request_id {
                            mark_gateway_request_upstream(
                                &state, req_id, &provider_name, &model_name,
                                prompt, completion, total, usage.first_byte_at,
                                usage.first_byte_at.map(|ft| (finished - ft).num_milliseconds()),
                                cost, Some(routing), Some(failure_json),
                            ).await;
                            finish_gateway_request(
                                &state, req_id, Some(status.as_u16() as i32),
                                body_json.as_ref().map(redact_image_data),
                                Some(usage.bytes.len() as i64),
                                Some((finished - started_at).num_milliseconds()),
                            ).await;
                        }
                        if let Some(aid) = attempt_id {
                            finish_gateway_attempt(
                                &state, aid, Some(status.as_u16() as i32), None, None,
                                prompt, completion, total,
                                Some((finished - attempt_started).num_milliseconds()),
                            ).await;
                        }
                        (body_json, usage.bytes)
                    }
                };

                upsert_provider_snapshot(&state, &provider.name, model_name, status.as_u16() as i32, &upstream_headers).await;

                let body = match passthrough {
                    Some(body) => {
                        tokio::spawn(record);
                        body
                    }
                    // A non-streamed completion still reaches the client as SSE.
                    None => {
                        let (json, raw) = record.await;
                        let bytes = json.as_ref().and_then(wrap_json_completion_as_sse).unwrap_or(raw);
                        axum::body::Body::from(bytes)
                    }
                };
                let mut response = Response::new(body);
                *response.status_mut() = status;
                let h = response.headers_mut();
                h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream; charset=utf-8"));
                h.insert(
                    HeaderName::from_static("x-zwork-router-provider"),
                    HeaderValue::from_str(&provider.name).unwrap_or_else(|_| HeaderValue::from_static("unknown")),
                );
                h.insert(
                    HeaderName::from_static("x-zwork-router-model"),
                    HeaderValue::from_str(tier.alias).unwrap_or_else(|_| HeaderValue::from_static("unknown")),
                );
                h.insert(
                    HeaderName::from_static("x-zwork-router-label"),
                    HeaderValue::from_str(&state.gateway.router_label)
                        .unwrap_or_else(|_| HeaderValue::from_static("zWork Router")),
                );
                return Ok(response);
            }
        };

        if let Some((status, kind, msg)) = failure {
            failures.push(msg.clone());
            if let Some(req_id) = request_id {
                if let Ok(aid) = insert_gateway_attempt(&state, req_id, attempt_number, &provider.name, model_name).await {
                    finish_gateway_attempt(
                        &state, aid, status, Some(kind), Some(&msg),
                        None, None, None,
                        Some((Utc::now() - attempt_started).num_milliseconds()),
                    ).await;
                }
            }
        }
    }

    if let Some(request_id) = request_id {
        finish_gateway_request(
            &state,
            request_id,
            Some(StatusCode::BAD_GATEWAY.as_u16() as i32),
            Some(serde_json::json!({ "failures": failures })),
            None,
            Some((Utc::now() - started_at).num_milliseconds()),
        )
        .await;
        mark_gateway_request_upstream(
            &state, request_id, "", "", None, None, None, None, None, None,
            Some(routing_decision),
            Some(Value::Array(failures.iter().cloned().map(Value::String).collect())),
        ).await;
    }

    Err(upstreams_failed(tier, &failures))
}

/// Aspect ratios the image models accept (OpenRouter `image_config`).
const IMAGE_ASPECTS: &[&str] = &["1:1", "2:3", "3:2", "3:4", "4:3", "4:5", "5:4", "9:16", "16:9", "21:9"];

/// Pull the first generated image (a data URL) out of an OpenRouter chat
/// completion made with `modalities: ["image"]`.
fn first_generated_image(body: &Value) -> Option<String> {
    // `/images` (exact stills and GIFs) answers with bare base64 under `data`.
    if let Some(b64) = body.pointer("/data/0/b64_json").and_then(|v| v.as_str()) {
        let mime = body.pointer("/data/0/media_type").and_then(|v| v.as_str()).unwrap_or("image/gif");
        return mime.starts_with("image/").then(|| format!("data:{mime};base64,{b64}"));
    }
    body.pointer("/choices/0/message/images/0/image_url/url")
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("data:image/") || u.starts_with("https://"))
        .map(str::to_string)
}

/// Which model makes a picture, and the route name logged with it.
///
/// - Free plan: Seedream 5.0 Flash, always ($0.018 an image).
/// - Paid plans: Seedream 5.5 ($0.02 at up to ~1.5K), unless the agent marked
///   the picture `exact`: words or numbers that must read correctly, a precise
///   layout, or a photoreal brand asset. Those go to GPT Image 2.6 Flare
///   (token-billed; one still cost $0.087 when measured, 2026-12-07).
/// - Animated GIF (`animate`): paid plans only, GPT Image 2.6 Flare. `None`
///   on Free, so a still picture is never passed off as an animation. One
///   9-frame GIF cost $0.17 when measured (2026-12-07).
///
/// Each model can be swapped by env var without a rebuild.
fn image_route(plan: &str, exact: bool, animate: bool, env: impl Fn(&str) -> Option<String>) -> Option<(&'static str, String)> {
    let pick = |var: &str, default: &str| env(var).filter(|m| !m.trim().is_empty()).unwrap_or_else(|| default.to_string());
    let free = plan_rank(plan) < plan_rank("pro");
    if animate && free {
        return None;
    }
    Some(if free {
        ("image-free", pick("ZWORK_IMAGE_MODEL_FREE", "bytedance-seed/seedream-5-0-flash"))
    } else if animate {
        ("image-gif", pick("ZWORK_IMAGE_MODEL_GIF", "openai/gpt-image-2.6-flare"))
    } else if exact {
        ("image-exact", pick("ZWORK_IMAGE_MODEL_EXACT", "openai/gpt-image-2.6-flare"))
    } else {
        ("image", pick("ZWORK_IMAGE_MODEL", "bytedance-seed/seedream-5-5"))
    })
}

/// The OpenRouter endpoint and body for a routed picture. GPT Image 2.6 Flare
/// (`exact` and GIF) is refused by chat completions and only answers on the
/// Images API; the Seedream routes stay on chat completions.
fn image_upstream(route: &str, model: &str, prompt: &str, aspect: &str) -> (&'static str, Value) {
    if !matches!(route, "image-exact" | "image-gif") {
        let body = serde_json::json!({
            "model": model,
            "modalities": ["image"],
            "messages": [{ "role": "user", "content": prompt }],
            "image_config": { "aspect_ratio": aspect },
        });
        return ("chat/completions", body);
    }
    let mut body = serde_json::json!({ "model": model, "prompt": prompt, "aspect_ratio": aspect });
    if route == "image-gif" {
        body["output_format"] = "gif".into();
    }
    ("images", body)
}

/// `POST /api/images/generate {prompt, aspect, exact?, animate?}` → `{image, model}`. The app's
/// `generate_image` tool calls this so the OpenRouter key stays here. Signed-in
/// users only; spend is booked like a chat request, so it counts toward the
/// plan's allowance (the free model books $0). A failure books nothing.
async fn image_generate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !state.features.hosted_gateway {
        return Err((StatusCode::NOT_FOUND, "hosted_gateway_disabled".to_string()));
    }
    let started_at = Utc::now();
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|status| (status, "gateway_access_denied".to_string()))?;
    let Some(user) = resolve_app_user(&state, access)
        .await
        .map_err(|status| (status, "gateway_user_resolution_failed".to_string()))?
    else {
        return Err((StatusCode::UNAUTHORIZED, "sign_in_required".to_string()));
    };

    let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim();
    if prompt.is_empty() || prompt.chars().count() > 4000 {
        return Err((StatusCode::BAD_REQUEST, "prompt_must_be_1_to_4000_chars".to_string()));
    }
    let aspect = body.get("aspect").and_then(|v| v.as_str()).unwrap_or("1:1");
    if !IMAGE_ASPECTS.contains(&aspect) {
        return Err((StatusCode::BAD_REQUEST, format!("unsupported_aspect: {aspect}")));
    }

    let tier = hosted_tier("zwork-auto").expect("zwork-auto is in the hosted lineup");
    // Mid-run, like a tool call: no concurrent-run check, continuation headroom.
    enforce_usage(&state, &user, tier, RequestKind::Continuation).await?;

    let Some(provider) = state
        .gateway
        .providers
        .iter()
        .find(|p| p.protocol == GatewayProtocol::OpenAi)
        .cloned()
    else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "hosted_gateway_not_configured".to_string()));
    };
    let exact = body.get("exact").and_then(|v| v.as_bool()).unwrap_or(false);
    let animate = body.get("animate").and_then(|v| v.as_bool()).unwrap_or(false);
    let Some((route, model)) = image_route(&user.tier, exact, animate, |k| std::env::var(k).ok()) else {
        return Err((StatusCode::FORBIDDEN, "animated_images_need_a_paid_plan".to_string()));
    };
    let (path, upstream_body) = image_upstream(route, &model, prompt, aspect);

    let run_id = run_id_from_headers(&headers);
    let meta = GatewayRequestMeta {
        chat_id: header_str(&headers, "x-zwork-chat-id"),
        project_id: header_str(&headers, "x-zwork-project-id"),
        app_version: header_str(&headers, "x-zwork-app-version"),
        os: header_str(&headers, "x-zwork-os"),
        request_payload: Some(upstream_body.clone()),
        stream: Some(false),
        model_tier: Some("image".to_string()),
        route: Some(route.to_string()),
        ..Default::default()
    };
    let request_id = insert_gateway_request(&state, &user.user_id, &run_id, RequestKind::Continuation, &meta)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "gateway_request_log_failed".to_string()))?;

    let endpoint = format!("{}/{path}", provider.base_url.trim_end_matches('/'));
    let result = state
        .http_client
        .post(endpoint)
        .header("Authorization", format!("Bearer {}", provider.api_key))
        .header("X-Title", "zWork Router")
        .header("HTTP-Referer", "https://tryzwork.app")
        .json(&upstream_body)
        .send()
        .await;

    let (status, json) = match result {
        Ok(resp) => {
            let status = resp.status();
            (status, resp.json_capped::<Value>(http_body::LARGE).await.unwrap_or(Value::Null))
        }
        Err(_) => (StatusCode::BAD_GATEWAY, Value::Null),
    };
    let image = status.is_success().then(|| first_generated_image(&json)).flatten();
    // Only a delivered image is charged.
    let cost = image.as_ref().and_then(|_| usage_cost(&json));
    let finished = Utc::now();
    mark_gateway_request_upstream(
        &state, request_id, &provider.name, &model, None, None, None, None,
        Some((finished - started_at).num_milliseconds()), cost, None, None,
    )
    .await;
    finish_gateway_request(
        &state,
        request_id,
        Some(status.as_u16() as i32),
        Some(redact_image_data(&json)),
        None,
        Some((finished - started_at).num_milliseconds()),
    )
    .await;

    match image {
        Some(image) => Ok(Json(serde_json::json!({ "image": image, "model": model }))),
        None => {
            let detail = json
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("no image in the response");
            Err((StatusCode::BAD_GATEWAY, format!("image_generation_failed: {detail}")))
        }
    }
}

async fn ai_proxy_anthropic(
    State(state): State<AppState>,
    req: Request<axum::body::Body>,
) -> Result<Response<axum::body::Body>, (StatusCode, String)> {
    if !state.features.hosted_gateway {
        return Err((StatusCode::NOT_FOUND, "hosted_gateway_disabled".to_string()));
    }

    let started_at = Utc::now();
    let headers = req.headers().clone();
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|status| (status, "gateway_access_denied".to_string()))?;
    let run_id = run_id_from_headers(&headers);
    let request_kind = request_kind_from_headers(&headers);
    let app_user = resolve_app_user(&state, access)
        .await
        .map_err(|status| (status, "gateway_user_resolution_failed".to_string()))?;
    let request_kind =
        infer_request_kind(&state, &headers, app_user.as_ref(), &run_id, request_kind).await;

    let Some(provider) = state
        .gateway
        .providers
        .iter()
        .find(|p| p.protocol == GatewayProtocol::Anthropic)
        .cloned()
    else {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "hosted_gateway_not_configured".to_string(),
        ));
    };

    let body_bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024 * 10)
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "request_body_too_large".to_string(),
            )
        })?;
    let body_json: Value = serde_json::from_slice(&body_bytes).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            "invalid_messages_payload".to_string(),
        )
    })?;

    let requested_model = body_json
        .get("model")
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_string();
    let tier = hosted_tier(&requested_model).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("unsupported_model: {requested_model}"),
        )
    })?;
    if tier.alias == "zwork-free" {
        zwork_free_gate(&state, app_user.as_ref(), &body_json).await?;
    }
    match &app_user {
        Some(user) => enforce_usage(&state, user, tier, request_kind).await?,
        None if plan_rank(tier.plan) > 0 => {
            return Err((StatusCode::FORBIDDEN, "model_requires_pro_tier".to_string()));
        }
        None => {}
    }
    let (route, route_reason) =
        choose_route(&state, tier, app_user.as_ref(), &run_id, request_kind, &body_json).await;

    let request_payload = redact_image_data(&body_json);
    let meta = GatewayRequestMeta {
        chat_id: header_str(&headers, "x-zwork-chat-id"),
        project_id: header_str(&headers, "x-zwork-project-id"),
        app_version: header_str(&headers, "x-zwork-app-version"),
        os: header_str(&headers, "x-zwork-os"),
        request_payload: Some(request_payload),
        request_body_size_bytes: Some(body_bytes.len() as i64),
        stream: Some(true),
        max_tokens: body_json.get("max_tokens").and_then(|v| v.as_i64()),
        tool_count: body_json
            .get("tools")
            .and_then(|v| v.as_array())
            .map(|a| a.len() as i32),
        run_trigger: header_str(&headers, "x-zwork-trigger"),
        model_tier: Some(tier.alias.to_string()),
        route: Some(route.as_str().to_string()),
    };

    let request_id = if let Some(user) = &app_user {
        Some(
            insert_gateway_request(&state, &user.user_id, &run_id, request_kind, &meta)
                .await
                .map_err(|_| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "gateway_request_log_failed".to_string(),
                    )
                })?,
        )
    } else {
        None
    };

    let candidates = route_models(&state.gateway.free_model_list, route, tier);
    let routing_decision = serde_json::json!({
        "requested_model": requested_model,
        "tier": tier.alias,
        "route": route.as_str(),
        "why": route_reason,
        "candidates": candidates,
    });
    let mut failures: Vec<String> = Vec::new();
    let cache_session = cache_session_id(&headers, &run_id);

    for (attempt_index, model_name) in candidates.iter().enumerate() {
        let model_name = model_name.as_str();
        let attempt_number = attempt_index as i32 + 1;
        let attempt_started = Utc::now();
        if let Some(skip) = free_skip(model_name) {
            failures.push(skip);
            continue;
        }
        let mut attempt_body = body_json.clone();
        prepare_upstream_body(&mut attempt_body, model_name, &cache_session);
        if let Some(obj) = attempt_body.as_object_mut() {
            obj.insert("stream".to_string(), Value::Bool(true));
        }

        let endpoint = format!("{}/v1/messages", provider.base_url.trim_end_matches('/'));
        let resp = state
            .http_client
            .post(endpoint)
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", provider.api_key))
            .header("x-api-key", provider.api_key.clone())
            .header("anthropic-version", "2023-06-01")
            .header("X-Title", "zWork Router")
            .header("HTTP-Referer", "https://tryzwork.app")
            .json(&attempt_body)
            .send()
            .await;

        let resp = match resp {
            Ok(resp) if resp.status().is_success() => resp,
            other => {
                let (status, kind, msg) = match other {
                    Err(e) => (None, "unreachable", format!("{}:{} unreachable: {}", provider.name, model_name, e)),
                    Ok(resp) => {
                        let status = resp.status();
                        let reset = resp.headers().get("x-ratelimit-reset").and_then(|v| v.to_str().ok()).map(str::to_string);
                        let text = resp.error_text().await;
                        note_free_failure(model_name, status, reset.as_deref(), &text);
                        let detail = text.chars().take(500).collect::<String>();
                        tracing::warn!("Anthropic-shape upstream {}:{} returned {} {}", provider.name, model_name, status.as_u16(), detail);
                        (Some(status.as_u16() as i32), "upstream_error", format!("{}:{} {} {}", provider.name, model_name, status.as_u16(), detail))
                    }
                };
                failures.push(msg.clone());
                if let Some(req_id) = request_id {
                    if let Ok(aid) = insert_gateway_attempt(&state, req_id, attempt_number, &provider.name, model_name).await {
                        finish_gateway_attempt(
                            &state, aid, status, Some(kind), Some(&msg),
                            None, None, None,
                            Some((Utc::now() - attempt_started).num_milliseconds()),
                        ).await;
                    }
                }
                continue;
            }
        };

        let status = resp.status();
        let upstream_headers = resp.headers().clone();
        let attempt_id = match request_id {
            Some(req_id) => insert_gateway_attempt(&state, req_id, attempt_number, &provider.name, model_name).await.ok(),
            None => None,
        };
        let (body, usage_rx) = stream_with_usage(resp.bytes_stream(), true);

        if let Some(req_id) = request_id {
            let state = state.clone();
            let provider_name = provider.name.clone();
            let model_name = model_name.to_string();
            let routing = routing_decision.clone();
            let failure_json = Value::Array(failures.iter().cloned().map(Value::String).collect());
            tokio::spawn(async move {
                let Ok(usage) = usage_rx.await else { return };
                let finished = Utc::now();
                let cost = usage.cost_usd.or_else(|| {
                    estimate_cost(&model_name, usage.prompt_tokens, usage.completion_tokens)
                });
                mark_gateway_request_upstream(
                    &state, req_id, &provider_name, &model_name,
                    usage.prompt_tokens, usage.completion_tokens, usage.total_tokens,
                    usage.first_byte_at,
                    usage.first_byte_at.map(|ft| (finished - ft).num_milliseconds()),
                    cost, Some(routing), Some(failure_json),
                ).await;
                finish_gateway_request(
                    &state, req_id, Some(status.as_u16() as i32), None, None,
                    Some((finished - started_at).num_milliseconds()),
                ).await;
                if let Some(aid) = attempt_id {
                    finish_gateway_attempt(
                        &state, aid, Some(status.as_u16() as i32), None, None,
                        usage.prompt_tokens, usage.completion_tokens, usage.total_tokens,
                        Some((finished - attempt_started).num_milliseconds()),
                    ).await;
                }
            });
        }
        upsert_provider_snapshot(&state, &provider.name, model_name, status.as_u16() as i32, &upstream_headers).await;

        let mut response = Response::new(body.unwrap_or_default());
        *response.status_mut() = status;
        let h = response.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream; charset=utf-8"));
        h.insert(HeaderName::from_static("x-zwork-router-provider"), HeaderValue::from_static("OpenRouter"));
        h.insert(
            HeaderName::from_static("x-zwork-router-model"),
            HeaderValue::from_str(tier.alias).unwrap_or_else(|_| HeaderValue::from_static("unknown")),
        );
        h.insert(
            HeaderName::from_static("x-zwork-router-label"),
            HeaderValue::from_str(&state.gateway.router_label)
                .unwrap_or_else(|_| HeaderValue::from_static("zWork Router")),
        );
        return Ok(response);
    }

    if let Some(request_id) = request_id {
        finish_gateway_request(
            &state,
            request_id,
            Some(StatusCode::BAD_GATEWAY.as_u16() as i32),
            Some(serde_json::json!({ "failures": failures })),
            None,
            Some((Utc::now() - started_at).num_milliseconds()),
        )
        .await;
        mark_gateway_request_upstream(
            &state, request_id, "", "", None, None, None, None, None, None,
            Some(routing_decision),
            Some(Value::Array(failures.iter().cloned().map(Value::String).collect())),
        ).await;
    }

    Err(upstreams_failed(tier, &failures))
}

/// Public, no-login chat demo at `POST /api/demo/chat`.
///
/// Streams an Anthropic-shaped SSE response from the same OpenRouter provider
/// the authenticated gateway's Flash route uses (DeepSeek Flash), but WITHOUT calling `ensure_gateway_access`
/// — there is no token, no cookie, no DB user. Abuse is bounded by:
///   - a tower-governor per-IP burst limiter on the route (see `demo_router`)
///   - a per-IP daily message cap enforced here (`DemoConfig.daily_counts`)
///   - hard caps on message count and total content size
///
/// The body shape matches what `minimal-chat/src/lib/demoApi.ts` sends:
/// `{ messages: [{ role: "user"|"assistant", content: string }] }`. Only the
/// last user message is forwarded as the turn to answer (multi-turn context is
/// reconstructed from the prior messages array).
async fn demo_chat(
    State(state): State<AppState>,
    peer: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
    Json(body): Json<DemoChatBody>,
) -> Result<Response, (StatusCode, String)> {
    if !state.demo.enabled {
        return Err((StatusCode::NOT_FOUND, "demo_disabled".to_string()));
    }
    if !state.features.hosted_gateway || state.gateway.providers.is_empty() {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "demo_backend_not_configured".to_string(),
        ));
    }

    // Pick the Anthropic-protocol provider (OpenRouter's /v1/messages).
    // This is the same upstream `/api/v1/messages` uses.
    let provider = state
        .gateway
        .providers
        .iter()
        .find(|p| p.protocol == GatewayProtocol::Anthropic)
        .cloned()
        .ok_or((
            StatusCode::SERVICE_UNAVAILABLE,
            "no_anthropic_provider".to_string(),
        ))?;

    // Per-IP daily cap. Hash the IP so the raw value is never stored.
    let today = Utc::now().ordinal();
    let ip_key = demo_ip_key(peer.map(|p| p.0.ip()), &headers, &state.demo.system_prompt);
    {
        let counter = &state.demo.daily_counts;
        counter.prune(today);
        let used = counter.count_for_today(&ip_key, today);
        if used >= state.demo.daily_requests_per_ip {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                "daily_demo_limit_reached".to_string(),
            ));
        }
    }

    // Validate + cap the conversation window.
    let messages = body.messages;
    if messages.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "empty_messages".to_string()));
    }
    if messages.len() > state.demo.max_messages {
        return Err((StatusCode::BAD_REQUEST, "too_many_messages".to_string()));
    }
    let total_chars: usize = messages
        .iter()
        .map(|m| m.content.chars().count())
        .sum();
    if total_chars > state.demo.max_total_chars {
        return Err((StatusCode::BAD_REQUEST, "message_too_long".to_string()));
    }

    // Rebuild as Anthropic Messages content blocks. The demo keeps it text-only.
    let upstream_messages: Vec<Value> = messages
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "role": m.role,
                "content": m.content,
            })
        })
        .collect();

    let model = provider.primary_model.clone();
    let upstream_body = serde_json::json!({
        "model": model,
        "max_tokens": state.demo.max_tokens,
        "stream": true,
        "system": state.demo.system_prompt,
        "messages": upstream_messages,
    });

    let endpoint = format!("{}/v1/messages", provider.base_url.trim_end_matches('/'));
    let resp = state
        .http_client
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {}", provider.api_key))
        .header("x-api-key", provider.api_key.clone())
        .header("anthropic-version", "2023-06-01")
        .header("X-Title", "zWork Demo")
        .header("HTTP-Referer", "https://tryzwork.app")
        .json(&upstream_body)
        .send()
        .await
        .map_err(|e| {
            tracing::warn!("demo upstream unreachable: {e}");
            (
                StatusCode::BAD_GATEWAY,
                "demo_upstream_unreachable".to_string(),
            )
        })?;

    let status = resp.status();
    if !status.is_success() {
        let detail = resp
            .error_text()
            .await
            .chars()
            .take(300)
            .collect::<String>();
        tracing::warn!("demo upstream returned {}: {}", status.as_u16(), detail);
        return Err((StatusCode::BAD_GATEWAY, "demo_upstream_error".to_string()));
    }

    // Count this request against the daily cap only after we know the upstream
    // accepted it (so a 5xx from the provider doesn't burn a user's quota).
    state.demo.daily_counts.increment(&ip_key, today);

    // Pass the SSE stream straight through. `stream_with_usage` scans for
    // usage events; we drop the receiver (no DB row to write them to for a
    // anonymous demo) but still benefit from the stream plumbing.
    let upstream_body_stream = resp.bytes_stream();
    let (body, _usage_rx) = stream_with_usage(upstream_body_stream, true);
    let body = body.unwrap_or_default();

    let mut response = Response::new(body);
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    response.headers_mut().insert(
        HeaderName::from_static("x-zwork-router-provider"),
        HeaderValue::from_str(&provider.name)
            .unwrap_or_else(|_| HeaderValue::from_static("demo")),
    );
    response.headers_mut().insert(
        HeaderName::from_static("x-zwork-router-model"),
        HeaderValue::from_str(&model)
            .unwrap_or_else(|_| HeaderValue::from_static("demo-model")),
    );
    response.headers_mut().insert(
        HeaderName::from_static("x-zwork-router-label"),
        HeaderValue::from_static("zWork Demo"),
    );
    Ok(response)
}

#[derive(Deserialize)]
struct DemoChatBody {
    messages: Vec<DemoChatMessage>,
}

#[derive(Deserialize)]
struct DemoChatMessage {
    role: String,
    content: String,
}

/// Derive a stable, salted hash of the client IP for daily-limit accounting.
/// Falls back to a fixed bucket when no IP can be determined (e.g. a misconfigured
/// proxy) — that bucket shares the cap, which is the safe direction.
fn demo_ip_key(peer: Option<std::net::IpAddr>, headers: &HeaderMap, salt_source: &str) -> String {
    // The client behind Caddy, never a header a client picked (client_ip.rs).
    let raw = peer
        .map(|p| client_ip::client_ip(p, headers).to_string())
        .unwrap_or_else(|| "unknown".to_string());

    // Mix in the router label (or any app secret) so the stored hash can't be
    // correlated with IPs seen in other logs by a third party.
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(raw.as_bytes());
    hasher.update(b"|");
    hasher.update(salt_source.as_bytes());
    let digest = hasher.finalize();
    hex::encode(&digest[..16])
}

fn cors_allowed_origins() -> Vec<HeaderValue> {
    let raw = std::env::var("CORS_ALLOWED_ORIGINS").unwrap_or_else(|_| {
        [
            "tauri://localhost",
            "https://tauri.localhost",
            "http://tauri.localhost",
            "https://localhost:1420",
            "http://localhost:1420",
            "https://127.0.0.1:1420",
            "http://127.0.0.1:1420",
            "https://tryzwork.app",
            "https://www.tryzwork.app",
            "https://api.tryzwork.app",
            "https://app.tryzwork.app",
        ]
        .join(",")
    });

    raw.split(',')
        .filter_map(|value| HeaderValue::from_str(value.trim()).ok())
        .collect()
}

fn stripe_billing_ready(state: &AppState) -> bool {
    state.features.billing
        && !state.stripe_secret_key.trim().is_empty()
        && !std::env::var("STRIPE_PRICE_PRO_MONTHLY")
            .unwrap_or_default()
            .trim()
            .is_empty()
}

fn stripe_price_id(annual: bool, tier: &str) -> Option<String> {
    let tier_lower = tier.to_lowercase();
    if annual {
        let env_key = if tier_lower == "max" {
            "STRIPE_PRICE_MAX_ANNUAL"
        } else {
            "STRIPE_PRICE_PRO_ANNUAL"
        };
        let annual_price = std::env::var(env_key).unwrap_or_default();
        if !annual_price.trim().is_empty() {
            return Some(annual_price);
        }
        // Fall back to pro if max not configured
        if tier_lower == "max" {
            let pro_annual = std::env::var("STRIPE_PRICE_PRO_ANNUAL").unwrap_or_default();
            if !pro_annual.trim().is_empty() {
                return None; // Don't silently fall back — Max must have its own price
            }
        }
    }

    let env_key = if tier_lower == "max" {
        "STRIPE_PRICE_MAX_MONTHLY"
    } else {
        "STRIPE_PRICE_PRO_MONTHLY"
    };
    let monthly_price = std::env::var(env_key).unwrap_or_default();
    if monthly_price.trim().is_empty() {
        None
    } else {
        Some(monthly_price)
    }
}

/// STRIPE_API_BASE is only for trying the server against a stand-in Stripe.
fn stripe_url(path: &str) -> String {
    let base = std::env::var("STRIPE_API_BASE").unwrap_or_else(|_| "https://api.stripe.com".to_string());
    format!("{base}/v1/{path}")
}

/// A subscription as it is at Stripe right now. `Ok(None)` when Stripe doesn't know it.
async fn stripe_subscription(state: &AppState, id: &str) -> Result<Option<Value>, String> {
    let response = state
        .http_client
        .get(stripe_url(&format!("subscriptions/{id}")))
        .bearer_auth(&state.stripe_secret_key)
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(response.error_text().await);
    }
    response.json_capped(http_body::API).await.map(Some).map_err(|e| e.to_string())
}

/// Whether Stripe still counts this as a plan the person has, paid up or not.
fn subscription_is_live(status: &str) -> bool {
    matches!(status, "active" | "trialing" | "past_due" | "unpaid" | "paused")
}

/// What to ask Stripe's portal for, so it shows the new price and what is due
/// today, and changes the plan once the person agrees. `None` when there is
/// nothing to change: they already have this price.
fn plan_change_params(subscription: &Value, price_id: &str, success_url: &str) -> Option<Vec<(String, String)>> {
    let items = subscription["items"]["data"].as_array()?;
    let [item] = items.as_slice() else { return None };
    if item["price"]["id"] == price_id {
        return None;
    }
    let flow = [
        ("type", "subscription_update_confirm"),
        ("subscription_update_confirm][subscription", subscription["id"].as_str()?),
        ("subscription_update_confirm][items][0][id", item["id"].as_str()?),
        ("subscription_update_confirm][items][0][price", price_id),
        ("subscription_update_confirm][items][0][quantity", "1"),
        ("after_completion][type", "redirect"),
        ("after_completion][redirect][return_url", success_url),
    ];
    Some(flow.iter().map(|(key, value)| (format!("flow_data[{key}]"), value.to_string())).collect())
}

/// For someone who already has a plan: the page where they change it. A second
/// checkout would start a second subscription and charge them for both.
/// `None` when they have no live plan and should pay for a new one.
async fn change_plan_url(
    state: &AppState,
    user: &AppUser,
    price_id: &str,
    success_url: &str,
    cancel_url: &str,
) -> Result<Option<String>, (StatusCode, String)> {
    let Some(id) = user.subscription_id.as_deref().map(str::trim).filter(|id| !id.is_empty()) else { return Ok(None) };
    let mut customer = user.stripe_customer_id.clone().unwrap_or_default();
    let mut change = None;
    match stripe_subscription(state, id).await {
        Ok(Some(now)) if subscription_is_live(now["status"].as_str().unwrap_or("")) => {
            // The plan can sit under another customer after two sign-ins were merged.
            if let Some(owner) = now["customer"].as_str() {
                customer = owner.to_string();
            }
            change = plan_change_params(&now, price_id, success_url);
        }
        Ok(_) => return Ok(None),
        // Stripe can't say. What we have on file decides, and a live plan is never paid for twice.
        Err(why) => {
            warn!("couldn't read a subscription before checkout: {why}");
            if !subscription_is_live(user.subscription_status.as_deref().unwrap_or("")) {
                return Ok(None);
            }
        }
    }
    let base = vec![("customer".to_string(), customer), ("return_url".to_string(), cancel_url.to_string())];
    if let Some(change) = change {
        match stripe_portal_url(state, &[base.clone(), change].concat()).await {
            Ok(url) => return Ok(Some(url)),
            Err((_, why)) => error!(
                "Stripe's portal refused a plan change. Turn on \"Customers can switch plans\" with the Pro and Max prices in its settings: {why}"
            ),
        }
    }
    stripe_portal_url(state, &base).await.map(Some)
}

/// Opens Stripe's customer portal and returns its address.
async fn stripe_portal_url(state: &AppState, params: &[(String, String)]) -> Result<String, (StatusCode, String)> {
    let bad = |why: &str| (StatusCode::BAD_GATEWAY, why.to_string());
    let response = state
        .http_client
        .post(stripe_url("billing_portal/sessions"))
        .bearer_auth(&state.stripe_secret_key)
        .form(params)
        .send()
        .await
        .map_err(|_| bad("stripe_portal_create_failed"))?;
    if !response.status().is_success() {
        return Err((StatusCode::BAD_GATEWAY, response.error_text().await));
    }
    let payload: Value = response.json_capped(http_body::API).await.map_err(|_| bad("stripe_portal_payload_invalid"))?;
    match payload["url"].as_str().map(str::trim) {
        Some(url) if !url.is_empty() => Ok(url.to_string()),
        _ => Err(bad("stripe_portal_url_missing")),
    }
}

async fn ensure_stripe_customer(
    state: &AppState,
    user: &AppUser,
) -> Result<String, (StatusCode, String)> {
    if let Some(customer_id) = user
        .stripe_customer_id
        .as_ref()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return Ok(customer_id);
    }

    let params = vec![
        ("email".to_string(), user.email.clone()),
        ("name".to_string(), user.name.clone()),
        ("metadata[user_id]".to_string(), user.user_id.clone()),
    ];
    let response = state
        .http_client
        .post(stripe_url("customers"))
        .bearer_auth(&state.stripe_secret_key)
        .form(&params)
        .send()
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "stripe_customer_create_failed".to_string(),
            )
        })?;

    if !response.status().is_success() {
        let detail = response.error_text().await;
        return Err((StatusCode::BAD_GATEWAY, detail));
    }

    let payload: Value = response.json_capped(http_body::API).await.map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "stripe_customer_payload_invalid".to_string(),
        )
    })?;
    let customer_id = payload
        .get("id")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if customer_id.is_empty() {
        return Err((
            StatusCode::BAD_GATEWAY,
            "stripe_customer_id_missing".to_string(),
        ));
    }

    sqlx::query(
        r#"
        UPDATE app_users
        SET stripe_customer_id = $2,
            updated_at = NOW()
        WHERE user_id = $1
        "#,
    )
    .bind(&user.user_id)
    .bind(&customer_id)
    .execute(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "stripe_customer_persist_failed".to_string(),
        )
    })?;

    Ok(customer_id)
}

fn stripe_signature_valid(secret: &str, payload: &[u8], header_value: &str) -> bool {
    type HmacSha256 = Hmac<Sha256>;

    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header_value.split(',') {
        let mut pieces = part.trim().splitn(2, '=');
        let key = pieces.next().unwrap_or("").trim();
        let value = pieces.next().unwrap_or("").trim();
        if key == "t" {
            timestamp = Some(value.to_string());
        } else if key == "v1" {
            signatures.push(value.to_string());
        }
    }

    let timestamp = match timestamp {
        Some(value) if !value.is_empty() => value,
        _ => return false,
    };

    // Reject stale or future-dated timestamps to prevent webhook replay.
    // Stripe's recommended default tolerance is 5 minutes (300s).
    match timestamp.parse::<i64>() {
        Ok(ts) if (Utc::now().timestamp() - ts).abs() <= 300 => {}
        _ => return false,
    }

    let mut signed = timestamp.into_bytes();
    signed.push(b'.');
    signed.extend_from_slice(payload);

    for candidate in signatures {
        let expected = match hex::decode(candidate) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
            Ok(mac) => mac,
            Err(_) => return false,
        };
        mac.update(&signed);
        if mac.verify_slice(&expected).is_ok() {
            return true;
        }
    }

    false
}

fn subscription_tier(status: &str, price_id: Option<&String>) -> String {
    match status {
        "active" | "trialing" | "past_due" => {
            let max_monthly = std::env::var("STRIPE_PRICE_MAX_MONTHLY").unwrap_or_default();
            let max_annual = std::env::var("STRIPE_PRICE_MAX_ANNUAL").unwrap_or_default();
            if let Some(pid) = price_id {
                if !max_monthly.is_empty() && pid == &max_monthly {
                    return "max".to_string();
                }
                if !max_annual.is_empty() && pid == &max_annual {
                    return "max".to_string();
                }
            }
            "pro".to_string()
        }
        _ => "free".to_string(),
    }
}

/// The plan a person gets: what they pay for, or the plan an admin picked if
/// that's higher. So a renewal can't undo a hand-set Max, and an admin can't
/// take away a plan someone pays for (cancel it in Stripe for that).
/// The Stripe webhook's SQL does the same.
fn effective_plan(admin_tier: Option<&str>, paid_tier: &str) -> String {
    match admin_tier {
        Some(admin) if plan_rank(admin) > plan_rank(paid_tier) => admin.to_string(),
        _ => paid_tier.to_string(),
    }
}

/// When free months of Pro end after giving `months` more: counted from the
/// current end while some are still running, else from now.
fn free_months_end(
    current_end: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    months: u32,
) -> Option<DateTime<Utc>> {
    current_end
        .filter(|end| *end > now)
        .unwrap_or(now)
        .checked_add_months(chrono::Months::new(months))
}

/// The plan the app sees: free months lift Free to Pro until they end and
/// never touch a paid or pinned plan. `tier` is the stored one (what Stripe
/// and admins set). APP_USER_COLUMNS is what runs; this spells it out for the tests.
#[cfg(test)]
fn plan_with_free_months(tier: &str, free_pro_until: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    match free_pro_until {
        Some(end) if end > now && tier == "free" => "pro".to_string(),
        _ => tier.to_string(),
    }
}

/// Whether a Stripe subscription event may change an account. An account
/// tracks one subscription. While that one is live, events for any other
/// subscription leave the account alone, unless the other one is live and
/// pays for a higher plan (an upgrade bought through a second checkout).
/// Before this, someone paying twice (say a web row and a desktop row merged
/// into one) dropped to Free when they cancelled either subscription.
/// The Stripe webhook's SQL is what runs; this spells its rule out for the tests.
#[cfg(test)]
fn subscription_event_applies(
    tracked_subscription: Option<&str>,
    tracked_status: Option<&str>,
    account_tier: &str,
    event_subscription: &str,
    event_active: bool,
    event_tier: &str,
) -> bool {
    let Some(tracked) = tracked_subscription.filter(|s| !s.is_empty()) else { return true };
    if event_subscription.is_empty() || event_subscription == tracked {
        return true;
    }
    if !matches!(tracked_status, Some("active" | "trialing")) {
        return true;
    }
    event_active && plan_rank(event_tier) > plan_rank(account_tier)
}

fn stripe_timestamp_to_datetime(value: Option<i64>) -> Option<DateTime<Utc>> {
    value.and_then(|seconds| DateTime::<Utc>::from_timestamp(seconds, 0))
}

async fn billing_checkout(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BillingCheckoutRequest>,
) -> Result<Json<BillingSessionResponse>, (StatusCode, String)> {
    if !state.features.billing {
        return Err((StatusCode::NOT_FOUND, "billing_disabled".to_string()));
    }

    if !stripe_billing_ready(&state) {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "stripe_billing_not_configured".to_string(),
        ));
    }

    if body.success_url.trim().is_empty() || body.cancel_url.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "success_and_cancel_urls_required".to_string(),
        ));
    }

    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|status| (status, "access_denied".to_string()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|status| (status, "user_lookup_failed".to_string()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".to_string()))?;
    let tier = body.tier.as_deref().unwrap_or("pro");
    let price_id = stripe_price_id(body.annual.unwrap_or(false), tier).ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        "stripe_price_not_configured".to_string(),
    ))?;
    if let Some(url) = change_plan_url(&state, &user, &price_id, body.success_url.trim(), body.cancel_url.trim()).await? {
        return Ok(Json(BillingSessionResponse { url }));
    }
    let customer_id = ensure_stripe_customer(&state, &user).await?;

    let params = vec![
        ("mode".to_string(), "subscription".to_string()),
        ("customer".to_string(), customer_id),
        ("client_reference_id".to_string(), user.user_id.clone()),
        (
            "success_url".to_string(),
            body.success_url.trim().to_string(),
        ),
        ("cancel_url".to_string(), body.cancel_url.trim().to_string()),
        ("line_items[0][price]".to_string(), price_id),
        ("line_items[0][quantity]".to_string(), "1".to_string()),
        ("metadata[user_id]".to_string(), user.user_id.clone()),
        (
            "subscription_data[metadata][user_id]".to_string(),
            user.user_id.clone(),
        ),
        ("allow_promotion_codes".to_string(), "true".to_string()),
    ];

    let response = state
        .http_client
        .post(stripe_url("checkout/sessions"))
        .bearer_auth(&state.stripe_secret_key)
        .form(&params)
        .send()
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "stripe_checkout_create_failed".to_string(),
            )
        })?;

    if !response.status().is_success() {
        let detail = response.error_text().await;
        return Err((StatusCode::BAD_GATEWAY, detail));
    }

    let payload: Value = response.json_capped(http_body::API).await.map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "stripe_checkout_payload_invalid".to_string(),
        )
    })?;
    let url = payload
        .get("url")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if url.is_empty() {
        return Err((
            StatusCode::BAD_GATEWAY,
            "stripe_checkout_url_missing".to_string(),
        ));
    }

    Ok(Json(BillingSessionResponse { url }))
}

async fn billing_portal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BillingPortalRequest>,
) -> Result<Json<BillingSessionResponse>, (StatusCode, String)> {
    if !state.features.billing {
        return Err((StatusCode::NOT_FOUND, "billing_disabled".to_string()));
    }

    if !stripe_billing_ready(&state) {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "stripe_billing_not_configured".to_string(),
        ));
    }

    if body.return_url.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "return_url_required".to_string()));
    }

    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|status| (status, "access_denied".to_string()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|status| (status, "user_lookup_failed".to_string()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".to_string()))?;
    let customer_id = ensure_stripe_customer(&state, &user).await?;

    let params = vec![
        ("customer".to_string(), customer_id),
        ("return_url".to_string(), body.return_url.trim().to_string()),
    ];
    let url = stripe_portal_url(&state, &params).await?;
    Ok(Json(BillingSessionResponse { url }))
}

async fn stripe_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    if !state.features.billing {
        return (StatusCode::NOT_FOUND, "Billing disabled").into_response();
    }

    if state.stripe_webhook_secret.trim().is_empty() {
        return (StatusCode::ACCEPTED, "Stripe disabled").into_response();
    }

    let signature = match headers
        .get("stripe-signature")
        .and_then(|value| value.to_str().ok())
    {
        Some(value) if stripe_signature_valid(&state.stripe_webhook_secret, &body, value) => value,
        _ => return (StatusCode::BAD_REQUEST, "Invalid Stripe signature").into_response(),
    };
    let _ = signature;

    let event: Value = match serde_json::from_slice(&body) {
        Ok(event) => event,
        Err(_) => return (StatusCode::BAD_REQUEST, "Invalid Stripe payload").into_response(),
    };

    let event_type = event
        .get("type")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let mut object = event
        .get("data")
        .and_then(|value| value.get("object"))
        .cloned()
        .unwrap_or(Value::Null);
    // Stripe doesn't promise the order of its events: "created, not paid yet" can
    // arrive after "paid" and would put someone who paid back on Free. So the
    // subscription as it is now counts, not as it was when the event was made.
    if matches!(event_type, "customer.subscription.created" | "customer.subscription.updated") {
        match stripe_subscription(&state, object["id"].as_str().unwrap_or("")).await {
            Ok(Some(now)) => object = now,
            Ok(None) => {}
            Err(why) => warn!("stripe webhook: using the event's own copy of the subscription: {why}"),
        }
    }
    // Anything but a 2xx makes Stripe send the event again, for up to three days.
    // Saying "received" when the database failed left someone who paid on Free.
    let failed = |err: sqlx::Error| {
        error!("stripe webhook: {event_type} wasn't saved, Stripe will send it again: {err}");
        (StatusCode::INTERNAL_SERVER_ERROR, "Not saved, send it again").into_response()
    };

    match event_type {
        "checkout.session.completed" => {
            let customer_id = object
                .get("customer")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let subscription_id = object
                .get("subscription")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let user_id = object
                .get("client_reference_id")
                .and_then(|value| value.as_str())
                .or_else(|| {
                    object
                        .get("metadata")
                        .and_then(|value| value.get("user_id"))
                        .and_then(|value| value.as_str())
                })
                .unwrap_or("");

            if !user_id.is_empty() {
                // A live plan stays the one we follow; the subscription's own
                // events decide whether a second one takes over.
                let saved = sqlx::query(
                    r#"
                    UPDATE app_users
                    SET stripe_customer_id = COALESCE(NULLIF($2, ''), stripe_customer_id),
                        subscription_id = CASE
                            WHEN subscription_id <> '' AND subscription_status IN ('active', 'trialing') THEN subscription_id
                            ELSE COALESCE(NULLIF($3, ''), subscription_id) END,
                        updated_at = NOW()
                    WHERE user_id = COALESCE(
                        (SELECT a.user_id FROM app_user_aliases a WHERE a.alias_id = $1), $1)
                    "#,
                )
                .bind(user_id)
                .bind(customer_id)
                .bind(subscription_id)
                .execute(&state.db)
                .await;
                if let Err(err) = saved {
                    return failed(err);
                }
            }
        }
        "customer.subscription.created"
        | "customer.subscription.updated"
        | "customer.subscription.deleted" => {
            let customer_id = object
                .get("customer")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let subscription_id = object
                .get("id")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let status = object
                .get("status")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let user_id = object
                .get("metadata")
                .and_then(|value| value.get("user_id"))
                .and_then(|value| value.as_str())
                .map(|value| value.to_string())
                .or_else(|| {
                    if customer_id.is_empty() {
                        None
                    } else {
                        Some(String::new())
                    }
                });
            let price_id = object
                .get("items")
                .and_then(|value| value.get("data"))
                .and_then(|value| value.as_array())
                .and_then(|items| items.first())
                .and_then(|item| item.get("price"))
                .and_then(|price| price.get("id"))
                .and_then(|value| value.as_str())
                .map(|value| value.to_string());
            // Stripe's newer versions keep the end of the period on the item.
            let current_period_end = stripe_timestamp_to_datetime(
                object["current_period_end"].as_i64().or_else(|| object["items"]["data"][0]["current_period_end"].as_i64()),
            );

            if let Some(user_id) = user_id {
                // When the subscription becomes active for the first time,
                // stamp subscription_started_at. When it ends, stamp
                // subscription_ended_at so the revenue dashboard can compute churn.
                let is_active = status == "active" || status == "trialing";
                let is_terminated = event_type == "customer.subscription.deleted"
                    || status == "canceled";
                // Find the row by user id (or an id linked to it), else by
                // Stripe customer. `prev` holds the plan from before the
                // update, for the audit log. Events for a second subscription
                // are skipped as `subscription_event_applies` says.
                let stripe_tier = subscription_tier(status, price_id.as_ref());
                let saved: Result<Vec<(String, String, String)>, _> = sqlx::query_as(
                    r#"
                    WITH prev AS (
                        SELECT user_id, tier FROM app_users
                        WHERE CASE
                            WHEN $1 <> '' THEN user_id = COALESCE(
                                (SELECT a.user_id FROM app_user_aliases a WHERE a.alias_id = $1), $1)
                            ELSE stripe_customer_id = NULLIF($2, '')
                        END
                        FOR UPDATE
                    )
                    UPDATE app_users u
                    SET stripe_customer_id = COALESCE(NULLIF($2, ''), u.stripe_customer_id),
                        subscription_id = CASE WHEN $3 = 'customer.subscription.deleted' THEN NULL ELSE NULLIF($4, '') END,
                        subscription_status = NULLIF($5, ''),
                        subscription_price_id = $6,
                        subscription_current_period_end = $7,
                        tier = CASE
                            WHEN u.admin_tier IS NOT NULL
                             AND (CASE u.admin_tier WHEN 'max' THEN 3 WHEN 'pro' THEN 2 ELSE 1 END)
                               > (CASE $8 WHEN 'max' THEN 3 WHEN 'pro' THEN 2 ELSE 1 END)
                            THEN u.admin_tier ELSE $8 END,
                        subscription_started_at = COALESCE(u.subscription_started_at, CASE WHEN $9 THEN NOW() ELSE NULL END),
                        subscription_ended_at = CASE WHEN $10 THEN NOW() ELSE u.subscription_ended_at END,
                        updated_at = NOW()
                    FROM prev
                    WHERE u.user_id = prev.user_id
                      AND (
                        u.subscription_id IS NULL OR u.subscription_id = ''
                        OR NULLIF($4, '') IS NULL
                        OR u.subscription_id = $4
                        OR COALESCE(u.subscription_status, '') NOT IN ('active', 'trialing')
                        OR ($9 AND (CASE $8 WHEN 'max' THEN 3 WHEN 'pro' THEN 2 ELSE 1 END)
                                 > (CASE u.tier WHEN 'max' THEN 3 WHEN 'pro' THEN 2 ELSE 1 END))
                      )
                    RETURNING u.user_id, prev.tier, u.tier
                    "#,
                )
                .bind(&user_id)
                .bind(customer_id)
                .bind(event_type)
                .bind(subscription_id)
                .bind(status)
                .bind(&price_id)
                .bind(current_period_end)
                .bind(&stripe_tier)
                .bind(is_active)
                .bind(is_terminated)
                .fetch_all(&state.db)
                .await;
                let changed = match saved {
                    Ok(rows) => rows,
                    Err(err) => return failed(err),
                };
                if changed.is_empty() && is_active {
                    // Someone pays and nothing here changed: a second subscription
                    // next to the one we follow, or an account we don't have.
                    error!("stripe webhook: {subscription_id} is paid for but belongs to no plan here");
                    audit_admin_action(
                        &state,
                        Some("stripe_webhook"),
                        "extra_subscription",
                        Some(&user_id).filter(|id| !id.is_empty()).map(String::as_str),
                        Some(serde_json::json!({ "subscription": subscription_id, "customer": customer_id, "subscription_status": status })),
                    )
                    .await;
                }
                for (target, from, to) in changed.iter().filter(|(_, from, to)| from != to) {
                    audit_admin_action(
                        &state,
                        Some("stripe_webhook"),
                        "tier_change",
                        Some(target),
                        Some(serde_json::json!({
                            "from": from,
                            "to": to,
                            "stripe_event": event_type,
                            "subscription_status": status,
                        })),
                    )
                    .await;
                }
            }
        }
        _ => {}
    }

    (StatusCode::OK, "Webhook received").into_response()
}

async fn get_user_by_google_id(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(google_id): Path<String>,
) -> Result<Json<User>, StatusCode> {
    let _ = ensure_owner_or_service(&state, &headers).await?;
    sqlx::query_as::<_, User>("SELECT * FROM users WHERE google_id = $1")
        .bind(&google_id)
        .fetch_optional(&state.db)
        .await
        .map(|user| user.map(Json).ok_or(StatusCode::NOT_FOUND))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

async fn upsert_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateUserRequest>,
) -> Result<Json<User>, StatusCode> {
    let _ = ensure_owner_or_service(&state, &headers).await?;
    let user = sqlx::query_as::<_, User>(
        r#"
        INSERT INTO users (google_id, email, name, picture_url)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (google_id)
        DO UPDATE SET
            email = EXCLUDED.email,
            name = EXCLUDED.name,
            picture_url = EXCLUDED.picture_url,
            updated_at = NOW()
        RETURNING *
        "#,
    )
    .bind(&req.google_id)
    .bind(&req.email)
    .bind(&req.name)
    .bind(&req.picture_url)
    .fetch_one(&state.db)
    .await
    .map(Json)
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(user)
}

async fn update_user_tier(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(google_id): Path<String>,
    Json(req): Json<UpdateTierRequest>,
) -> Result<Json<User>, StatusCode> {
    let _ = ensure_owner_or_service(&state, &headers).await?;
    sqlx::query_as::<_, User>(
        r#"
        UPDATE users
        SET
            tier = $2,
            subscription_id = $3,
            subscription_status = $4,
            subscription_end_date = $5,
            updated_at = NOW()
        WHERE google_id = $1
        RETURNING *
        "#,
    )
    .bind(&google_id)
    .bind(&req.tier)
    .bind(&req.subscription_id)
    .bind(&req.subscription_status)
    .bind(req.subscription_end_date.as_deref())
    .fetch_optional(&state.db)
    .await
    .map(|user| user.map(Json).ok_or(StatusCode::NOT_FOUND))
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

async fn session_me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AppUser>, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(with_team_models(&state.gateway.nvidia_api_key, user)))
}

/// The signed-in account, or the status to refuse with.
async fn signed_in_user(state: &AppState, headers: &HeaderMap) -> Result<AppUser, (StatusCode, String)> {
    let access = ensure_gateway_access(state, headers)
        .await
        .map_err(|status| (status, "access_denied".to_string()))?;
    resolve_app_user(state, access)
        .await
        .map_err(|status| (status, "user_lookup_failed".to_string()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".to_string()))
}

/// Redeem a single-use team code: the account gets team access, nothing else.
async fn team_redeem(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CouponRedeemRequest>,
) -> Result<Json<AppUser>, (StatusCode, String)> {
    let user = signed_in_user(&state, &headers).await?;
    let internal = |_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string());
    let mut tx = state.db.begin().await.map_err(internal)?;
    let used = sqlx::query(
        r#"
        UPDATE team_access_codes SET redeemed_by = $2, redeemed_at = NOW()
        WHERE code_hash = $1 AND redeemed_at IS NULL AND expires_at > NOW()
        "#,
    )
    .bind(hash_token(&body.code.trim().to_lowercase()))
    .bind(&user.user_id)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    if used.rows_affected() != 1 {
        return Err((StatusCode::FORBIDDEN, "invalid_access_code".to_string()));
    }
    let user: AppUser = sqlx::query_as(&format!(
        "UPDATE app_users SET team_access_at = NOW(), updated_at = NOW() WHERE user_id = $1 RETURNING {APP_USER_COLUMNS}"
    ))
    .bind(&user.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    audit_admin_action(&state, Some(&user.email), "team_access_redeem", Some(&user.user_id), None).await;
    Ok(Json(with_team_models(&state.gateway.nvidia_api_key, user)))
}

/// Accept the notice shown before the first use of a team model.
async fn team_accept(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AppUser>, (StatusCode, String)> {
    let user = signed_in_user(&state, &headers).await?;
    let user: AppUser = sqlx::query_as(&format!(
        r#"
        UPDATE app_users SET team_disclosure_at = COALESCE(team_disclosure_at, NOW()), updated_at = NOW()
        WHERE user_id = $1 AND team_access_at IS NOT NULL
        RETURNING {APP_USER_COLUMNS}
        "#
    ))
    .bind(&user.user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?
    .ok_or((StatusCode::FORBIDDEN, "team_access_required".to_string()))?;
    Ok(Json(with_team_models(&state.gateway.nvidia_api_key, user)))
}

async fn redeem_coupon(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CouponRedeemRequest>,
) -> Result<Json<AppUser>, (StatusCode, String)> {
    if !state.features.coupons {
        return Err((StatusCode::NOT_FOUND, "coupons_disabled".to_string()));
    }

    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|status| (status, "access_denied".to_string()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|status| (status, "user_lookup_failed".to_string()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".to_string()))?;
    let code = body.code.trim();

    if code.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "missing_access_code".to_string()));
    }

    let allowed = state
        .gateway
        .dev_coupon_codes
        .iter()
        .any(|candidate| candidate == code);
    if !allowed {
        return Err((StatusCode::FORBIDDEN, "invalid_access_code".to_string()));
    }

    let user = sqlx::query_as::<_, AppUser>(&format!(
        r#"
        UPDATE app_users
        SET tier = CASE WHEN tier = 'max' THEN 'max' ELSE 'pro' END,
            coupon_code = $2,
            updated_at = NOW()
        WHERE user_id = $1
        RETURNING {APP_USER_COLUMNS}
        "#
    ))
    .bind(&user.user_id)
    .bind(code)
    .fetch_one(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "access_code_update_failed".to_string(),
        )
    })?;

    Ok(Json(user))
}

// Admin Dashboard Handlers
async fn admin_metrics_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AdminMetricsOverview>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;

    let total_users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM app_users")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);

    let active_users_30d: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT user_id) FROM gateway_requests WHERE created_at > NOW() - INTERVAL '30 days'"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let active_users_7d: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT user_id) FROM gateway_requests WHERE created_at > NOW() - INTERVAL '7 days'"
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let new_users_this_week: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_users WHERE created_at > NOW() - INTERVAL '7 days'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let new_users_this_month: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_users WHERE created_at > NOW() - INTERVAL '30 days'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    // MRR + paid count come straight from Stripe so discounts (e.g. 100%-off
    // coupons) are accounted for. See compute_current_mrr for the rationale.
    let (mrr, paid_users) = compute_current_mrr(&state).await;

    let churn_rate = if active_users_30d > 0 {
        ((active_users_30d - active_users_7d) as f64) / (active_users_30d as f64)
    } else {
        0.0
    };

    let free_to_paid_conversion = if total_users > 0 {
        (paid_users as f64) / (total_users as f64)
    } else {
        0.0
    };


    let arpu = if total_users > 0 {
        mrr / (total_users as f64)
    } else {
        0.0
    };

    let (total_prompt, total_completion): (i64, i64) = sqlx::query_as(
        r#"SELECT COALESCE(SUM(prompt_tokens), 0)::bigint, COALESCE(SUM(completion_tokens), 0)::bigint FROM gateway_requests"#
    )
    .fetch_one(&state.db)
    .await
    .map(|(p, c): (i64, i64)| (p, c))
    .unwrap_or((0, 0));

    // Sum the per-request estimates (estimate_cost at request time) so this
    // matches the revenue and finance tabs instead of pricing every token as
    // DeepSeek flash.
    let estimated_cost: f64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(estimated_cost_usd), 0)::float8 FROM gateway_requests",
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0.0);

    Ok(Json(AdminMetricsOverview {
        total_users,
        active_users_30d,
        active_users_7d,
        new_users_this_week,
        new_users_this_month,
        churn_rate,
        paid_users,
        mrr,
        arpu,
        free_to_paid_conversion,
        total_prompt_tokens: total_prompt,
        total_completion_tokens: total_completion,
        estimated_cost_usd: (estimated_cost * 100.0).round() / 100.0,
    }))
}

async fn admin_list_users(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<AdminUserRow>>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;

    // Cost is the stored per-request estimate (tokens × that model's list
    // price), the same number the Finance tab sums.
    let users: Vec<AdminUserRow> = sqlx::query(
        r#"
        SELECT
            u.user_id,
            u.email,
            u.name,
            u.tier,
            u.created_at,
            MAX(g.created_at) as last_activity,
            COUNT(g.id) as total_requests,
            COALESCE(SUM(g.prompt_tokens), 0)::bigint as total_prompt_tokens,
            COALESCE(SUM(g.completion_tokens), 0)::bigint as total_completion_tokens,
            COALESCE(SUM(g.estimated_cost_usd), 0)::float8 as cost,
            COUNT(DISTINCT g.run_id) FILTER (WHERE g.created_at > NOW() - INTERVAL '30 days')::bigint as runs_30d,
            COUNT(DISTINCT g.run_id) FILTER (WHERE g.created_at > NOW() - INTERVAL '30 days' AND g.run_trigger = 'schedule')::bigint as scheduled_runs_30d,
            (ARRAY_AGG(g.app_version ORDER BY g.created_at DESC) FILTER (WHERE COALESCE(g.app_version, '') <> ''))[1] as app_version,
            u.stripe_customer_id,
            u.subscription_status,
            u.free_pro_until,
            u.free_pro_note,
            u.team_access_at
        FROM app_users u
        LEFT JOIN gateway_requests g ON u.user_id = g.user_id
        GROUP BY u.user_id, u.email, u.name, u.tier, u.created_at, u.stripe_customer_id, u.subscription_status,
                 u.free_pro_until, u.free_pro_note, u.team_access_at
        ORDER BY u.created_at DESC
        "#
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .into_iter()
    .map(|row| {
        let cost: f64 = row.get("cost");
        AdminUserRow {
            user_id: row.get("user_id"),
            email: row.get("email"),
            name: row.get("name"),
            tier: row.get("tier"),
            created_at: row.get("created_at"),
            last_activity: row.get("last_activity"),
            total_requests: row.get("total_requests"),
            total_prompt_tokens: row.get("total_prompt_tokens"),
            total_completion_tokens: row.get("total_completion_tokens"),
            estimated_cost_usd: (cost * 10_000.0).round() / 10_000.0,
            stripe_customer_id: row.get("stripe_customer_id"),
            subscription_status: row.get("subscription_status"),
            runs_30d: row.get("runs_30d"),
            scheduled_runs_30d: row.get("scheduled_runs_30d"),
            app_version: row.get("app_version"),
            free_pro_until: row.get("free_pro_until"),
            free_pro_note: row.get("free_pro_note"),
            team_access_at: row.get("team_access_at"),
        }
    })
    .collect();

    Ok(Json(users))
}

async fn admin_usage_by_time(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AdminDaysQuery>,
) -> Result<Json<Vec<AdminUsageByTime>>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;
    let days = q.days.clamp(1, 365);

    let usage: Vec<AdminUsageByTime> = sqlx::query(
        r#"
        SELECT
            DATE(created_at)::date as date,
            COUNT(*)::bigint as requests,
            COUNT(*) FILTER (WHERE request_kind = 'root')::bigint as roots,
            COUNT(*) FILTER (WHERE request_kind = 'continuation')::bigint as continuations,
            COALESCE(SUM(prompt_tokens), 0)::bigint as prompt_tokens,
            COALESCE(SUM(completion_tokens), 0)::bigint as completion_tokens,
            COALESCE(SUM(total_tokens), 0)::bigint as tokens
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
        GROUP BY DATE(created_at)
        ORDER BY date DESC
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .into_iter()
    .map(|row| AdminUsageByTime {
        date: row.get("date"),
        requests: row.get("requests"),
        roots: row.get("roots"),
        continuations: row.get("continuations"),
        prompt_tokens: row.get("prompt_tokens"),
        completion_tokens: row.get("completion_tokens"),
        tokens: row.get("tokens"),
    })
    .collect();

    Ok(Json(usage))
}

async fn admin_usage_by_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AdminDaysQuery>,
) -> Result<Json<Vec<AdminUsageByModel>>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;
    let days = q.days.clamp(1, 365);

    // Share is of the same window, so the percentages add up to 100.
    let total: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(total_tokens), 0)::bigint FROM gateway_requests \
         WHERE created_at > NOW() - ($1 || ' days')::INTERVAL",
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .unwrap_or(1);

    let usage: Vec<AdminUsageByModel> = sqlx::query(
        r#"
        SELECT
            MAX(provider_name) as provider_name,
            model_id,
            COUNT(*)::bigint as requests,
            COALESCE(SUM(prompt_tokens), 0)::bigint as prompt_tokens,
            COALESCE(SUM(completion_tokens), 0)::bigint as completion_tokens,
            COALESCE(SUM(total_tokens), 0)::bigint as tokens
        FROM gateway_requests
        WHERE model_id IS NOT NULL
          AND created_at > NOW() - ($1 || ' days')::INTERVAL
        GROUP BY model_id
        ORDER BY tokens DESC
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .into_iter()
    .map(|row| {
        let tokens: i64 = row.get("tokens");
        AdminUsageByModel {
            provider_name: row.get("provider_name"),
            model_id: row.get("model_id"),
            requests: row.get("requests"),
            prompt_tokens: row.get("prompt_tokens"),
            completion_tokens: row.get("completion_tokens"),
            tokens,
            percentage: if total > 0 {
                (tokens as f64 / total as f64) * 100.0
            } else {
                0.0
            },
        }
    })
    .collect();

    Ok(Json(usage))
}

async fn admin_update_user_tier(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Json(body): Json<AdminUpdatePlanRequest>,
) -> Result<Json<AppUser>, StatusCode> {
    let (actor_email, _owner) = ensure_owner_or_service_with_actor(&state, &headers).await?;

    // "free" / "pro" / "max" pin the plan: Stripe events keep it unless the
    // person pays for more (see effective_plan). "auto" unpins it and goes
    // back to what the subscription pays for.
    let pinned = match body.tier.as_str() {
        "free" | "pro" | "max" => Some(body.tier.clone()),
        "auto" => None,
        _ => return Err(StatusCode::BAD_REQUEST),
    };

    // Capture the prior plan for the audit trail before mutating.
    let (prior_tier, status, price_id): (String, Option<String>, Option<String>) = sqlx::query_as(
        r#"SELECT tier, subscription_status, subscription_price_id FROM app_users WHERE user_id = $1"#,
    )
    .bind(&user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    let paid = subscription_tier(status.as_deref().unwrap_or(""), price_id.as_ref());
    let tier = effective_plan(pinned.as_deref(), &paid);

    let user = sqlx::query_as::<_, AppUser>(&format!(
        r#"
        UPDATE app_users
        SET tier = $1, admin_tier = $2, updated_at = NOW()
        WHERE user_id = $3
        RETURNING {APP_USER_COLUMNS}
        "#
    ))
    .bind(&tier)
    .bind(&pinned)
    .bind(&user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    audit_admin_action(
        &state,
        actor_email.as_deref(),
        "tier_change",
        Some(&user_id),
        Some(serde_json::json!({
            "from": prior_tier,
            "to": tier,
            "pinned": pinned.is_some(),
        })),
    )
    .await;

    Ok(Json(user))
}

#[derive(Serialize)]
struct AdminTeamCode {
    code: String,
    expires_at: DateTime<Utc>,
}

/// Make a single-use code that gives one account team access. Shown once;
/// only its hash is kept. Unused codes run out after a week.
async fn admin_create_team_code(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AdminTeamCode>, StatusCode> {
    let (actor_email, _owner) = ensure_owner_or_service_with_actor(&state, &headers).await?;
    let code = format!("team-{}", &Uuid::new_v4().simple().to_string()[..16]);
    let expires_at = Utc::now() + chrono::Duration::days(7);
    sqlx::query("INSERT INTO team_access_codes (code_hash, created_by, expires_at) VALUES ($1, $2, $3)")
        .bind(hash_token(&code))
        .bind(actor_email.as_deref())
        .bind(expires_at)
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    audit_admin_action(
        &state,
        actor_email.as_deref(),
        "team_code_create",
        None,
        Some(serde_json::json!({ "code_hash": &hash_token(&code)[..12], "expires_at": expires_at })),
    )
    .await;
    Ok(Json(AdminTeamCode { code, expires_at }))
}

/// Take team access away. They'd need a new code to get it back.
async fn admin_revoke_team_access(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let (actor_email, _owner) = ensure_owner_or_service_with_actor(&state, &headers).await?;
    let was: Option<DateTime<Utc>> = sqlx::query_scalar(
        r#"
        WITH prev AS (SELECT user_id, team_access_at FROM app_users WHERE user_id = $1 FOR UPDATE)
        UPDATE app_users u SET team_access_at = NULL, updated_at = NOW()
        FROM prev WHERE u.user_id = prev.user_id
        RETURNING prev.team_access_at
        "#,
    )
    .bind(&user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    audit_admin_action(
        &state,
        actor_email.as_deref(),
        "team_access_revoke",
        Some(&user_id),
        Some(serde_json::json!({ "had_access_since": was })),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct AdminFreeMonthsRequest {
    months: u32,
    note: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct AdminFreeMonths {
    free_pro_until: Option<DateTime<Utc>>,
    free_pro_note: Option<String>,
}

/// Give someone free months of Pro, added after any they still have. They
/// end on their own (see APP_USER_COLUMNS); Stripe events never touch them.
async fn admin_grant_free_months(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Json(body): Json<AdminFreeMonthsRequest>,
) -> Result<Json<AdminFreeMonths>, (StatusCode, String)> {
    let (actor_email, _owner) = ensure_owner_or_service_with_actor(&state, &headers)
        .await
        .map_err(|status| (status, "forbidden".to_string()))?;
    let note = body.note.trim();
    if !(1..=24).contains(&body.months) {
        return Err((StatusCode::BAD_REQUEST, "months must be 1 to 24".to_string()));
    }
    if note.is_empty() || note.chars().count() > 200 {
        return Err((StatusCode::BAD_REQUEST, "a note of up to 200 characters is required".to_string()));
    }
    let internal = |_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string());

    let mut tx = state.db.begin().await.map_err(internal)?;
    let current: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT free_pro_until FROM app_users WHERE user_id = $1 FOR UPDATE")
            .bind(&user_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(internal)?
            .ok_or((StatusCode::NOT_FOUND, "user not found".to_string()))?;
    let until = free_months_end(current, Utc::now(), body.months)
        .ok_or((StatusCode::BAD_REQUEST, "date out of range".to_string()))?;
    let grant: AdminFreeMonths = sqlx::query_as(
        r#"
        UPDATE app_users SET free_pro_until = $2, free_pro_note = $3, updated_at = NOW()
        WHERE user_id = $1
        RETURNING free_pro_until, free_pro_note
        "#,
    )
    .bind(&user_id)
    .bind(until)
    .bind(note)
    .fetch_one(&mut *tx)
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;

    audit_admin_action(
        &state,
        actor_email.as_deref(),
        "free_months_grant",
        Some(&user_id),
        Some(serde_json::json!({
            "months": body.months,
            "note": note,
            "previous_until": current,
            "until": until,
        })),
    )
    .await;

    Ok(Json(grant))
}

/// End someone's free months of Pro now. They go back to what they pay for.
async fn admin_end_free_months(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
) -> Result<Json<AdminFreeMonths>, StatusCode> {
    let (actor_email, _owner) = ensure_owner_or_service_with_actor(&state, &headers).await?;
    let ended: AdminFreeMonths = sqlx::query_as(
        r#"
        WITH prev AS (
            SELECT user_id, free_pro_until, free_pro_note FROM app_users WHERE user_id = $1 FOR UPDATE
        )
        UPDATE app_users u SET free_pro_until = NULL, free_pro_note = NULL, updated_at = NOW()
        FROM prev WHERE u.user_id = prev.user_id
        RETURNING prev.free_pro_until, prev.free_pro_note
        "#,
    )
    .bind(&user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    audit_admin_action(
        &state,
        actor_email.as_deref(),
        "free_months_end",
        Some(&user_id),
        Some(serde_json::json!({
            "was_until": ended.free_pro_until,
            "note": ended.free_pro_note,
        })),
    )
    .await;

    Ok(Json(AdminFreeMonths { free_pro_until: None, free_pro_note: None }))
}

// ── Admin: operational health metrics ─────────────────────────────────────

#[derive(Deserialize)]
struct AdminDaysQuery {
    #[serde(default = "default_health_days")]
    days: i64,
}

fn default_health_days() -> i64 {
    7
}

#[derive(Serialize)]
struct AdminHealthStatusSlice {
    bucket: String,
    count: i64,
}

#[derive(Serialize)]
struct AdminHealthDayPoint {
    date: String,
    requests: i64,
    errors: i64,
    error_rate: f64,
    p50_latency_ms: Option<f64>,
    p95_latency_ms: Option<f64>,
    p99_latency_ms: Option<f64>,
    p50_ttft_ms: Option<f64>,
    p95_ttft_ms: Option<f64>,
}

#[derive(Serialize)]
struct AdminFailingModel {
    model_id: String,
    provider_name: Option<String>,
    total_requests: i64,
    failed_requests: i64,
    failure_rate: f64,
}

#[derive(Serialize)]
struct AdminHealthOverview {
    window_days: i64,
    total_requests: i64,
    failed_requests: i64,
    error_rate: f64,
    retried_requests: i64,
    status_breakdown: Vec<AdminHealthStatusSlice>,
    latency_p50_ms: Option<f64>,
    latency_p95_ms: Option<f64>,
    latency_p99_ms: Option<f64>,
    ttft_p50_ms: Option<f64>,
    ttft_p95_ms: Option<f64>,
    daily: Vec<AdminHealthDayPoint>,
    top_failing_models: Vec<AdminFailingModel>,
}

async fn admin_metrics_health(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AdminDaysQuery>,
) -> Result<Json<AdminHealthOverview>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;
    let days = q.days.clamp(1, 90);

    // Totals + error counts in the window. A request counts as "failed" when
    // upstream_status is null (we never got a response) or >= 400.
    let totals = sqlx::query(
        r#"
        SELECT
            COUNT(*)::bigint AS total,
            COUNT(*) FILTER (WHERE upstream_status IS NULL OR upstream_status >= 400)::bigint AS failed
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
        "#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let total_requests: i64 = totals.get("total");
    let failed_requests: i64 = totals.get("failed");
    let error_rate = if total_requests > 0 {
        failed_requests as f64 / total_requests as f64
    } else {
        0.0
    };

    // Retries: rows that have a non-null failure_history, OR that have more
    // than one gateway_attempt row.
    let retried_requests: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)::bigint FROM gateway_requests g
        WHERE g.created_at > NOW() - ($1 || ' days')::INTERVAL
          AND (
            g.failure_history IS NOT NULL
            OR (SELECT COUNT(*) FROM gateway_attempts a WHERE a.request_id = g.id) > 1
          )
        "#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    // Status-code bucket breakdown (2xx / 3xx / 4xx / 5xx / unknown).
    let status_rows = sqlx::query(
        r#"
        SELECT
            CASE
              WHEN upstream_status IS NULL THEN 'unknown'
              WHEN upstream_status < 300 THEN '2xx'
              WHEN upstream_status < 400 THEN '3xx'
              WHEN upstream_status < 500 THEN '4xx'
              ELSE '5xx'
            END AS bucket,
            COUNT(*)::bigint AS count
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
        GROUP BY bucket
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let status_breakdown: Vec<AdminHealthStatusSlice> = status_rows
        .into_iter()
        .map(|row| AdminHealthStatusSlice {
            bucket: row.get("bucket"),
            count: row.get("count"),
        })
        .collect();

    // Overall latency + TTFT percentiles (only over rows that finished).
    // percentile_cont returns NUMERIC, so cast to float8 for f64 decoding.
    let pct = sqlx::query(
        r#"
        SELECT
            percentile_cont(0.5)  WITHIN GROUP (ORDER BY total_duration_ms)::float8 AS p50,
            percentile_cont(0.95) WITHIN GROUP (ORDER BY total_duration_ms)::float8 AS p95,
            percentile_cont(0.99) WITHIN GROUP (ORDER BY total_duration_ms)::float8 AS p99
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
          AND total_duration_ms IS NOT NULL
        "#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let opt_f64 = |row: &sqlx::postgres::PgRow, col: &str| -> Option<f64> {
        row.get::<Option<f64>, _>(col)
    };
    let latency_p50_ms = opt_f64(&pct, "p50");
    let latency_p95_ms = opt_f64(&pct, "p95");
    let latency_p99_ms = opt_f64(&pct, "p99");

    let ttft = sqlx::query(
        r#"
        SELECT
            percentile_cont(0.5)  WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (first_token_at - started_at)) * 1000)::float8 AS p50,
            percentile_cont(0.95) WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (first_token_at - started_at)) * 1000)::float8 AS p95
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
          AND started_at IS NOT NULL AND first_token_at IS NOT NULL
        "#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let ttft_p50_ms = opt_f64(&ttft, "p50");
    let ttft_p95_ms = opt_f64(&ttft, "p95");

    // Daily series with per-day percentiles + error rate.
    let daily_rows = sqlx::query(
        r#"
        SELECT
            DATE(created_at)::date AS date,
            COUNT(*)::bigint AS requests,
            COUNT(*) FILTER (WHERE upstream_status IS NULL OR upstream_status >= 400)::bigint AS errors,
            percentile_cont(0.5)  WITHIN GROUP (ORDER BY total_duration_ms)::float8 AS p50,
            percentile_cont(0.95) WITHIN GROUP (ORDER BY total_duration_ms)::float8 AS p95,
            percentile_cont(0.99) WITHIN GROUP (ORDER BY total_duration_ms)::float8 AS p99,
            percentile_cont(0.5)  WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (first_token_at - started_at)) * 1000)::float8 AS t50,
            percentile_cont(0.95) WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (first_token_at - started_at)) * 1000)::float8 AS t95
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
        GROUP BY DATE(created_at)
        ORDER BY DATE(created_at)
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let daily: Vec<AdminHealthDayPoint> = daily_rows
        .into_iter()
        .map(|row| {
            let date: NaiveDate = row.get("date");
            let requests: i64 = row.get("requests");
            let errors: i64 = row.get("errors");
            AdminHealthDayPoint {
                date: date.to_string(),
                requests,
                errors,
                error_rate: if requests > 0 {
                    errors as f64 / requests as f64
                } else {
                    0.0
                },
                p50_latency_ms: row.get("p50"),
                p95_latency_ms: row.get("p95"),
                p99_latency_ms: row.get("p99"),
                p50_ttft_ms: row.get("t50"),
                p95_ttft_ms: row.get("t95"),
            }
        })
        .collect();

    // Top failing models.
    let failing_rows = sqlx::query(
        r#"
        SELECT
            COALESCE(model_id, '(unknown)') AS model_id,
            MAX(provider_name) AS provider_name,
            COUNT(*)::bigint AS total_requests,
            COUNT(*) FILTER (WHERE upstream_status IS NULL OR upstream_status >= 400)::bigint AS failed_requests
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
          AND model_id IS NOT NULL
        GROUP BY model_id
        HAVING COUNT(*) FILTER (WHERE upstream_status IS NULL OR upstream_status >= 400) > 0
        ORDER BY failed_requests DESC
        LIMIT 10
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let top_failing_models: Vec<AdminFailingModel> = failing_rows
        .into_iter()
        .map(|row| {
            let total: i64 = row.get("total_requests");
            let failed: i64 = row.get("failed_requests");
            AdminFailingModel {
                model_id: row.get("model_id"),
                provider_name: row.get("provider_name"),
                total_requests: total,
                failed_requests: failed,
                failure_rate: if total > 0 {
                    failed as f64 / total as f64
                } else {
                    0.0
                },
            }
        })
        .collect();

    Ok(Json(AdminHealthOverview {
        window_days: days,
        total_requests,
        failed_requests,
        error_rate,
        retried_requests,
        status_breakdown,
        latency_p50_ms,
        latency_p95_ms,
        latency_p99_ms,
        ttft_p50_ms,
        ttft_p95_ms,
        daily,
        top_failing_models,
    }))
}

#[derive(Serialize)]
struct AdminProviderHealth {
    provider_name: String,
    total_requests: i64,
    failed_requests: i64,
    failure_rate: f64,
    avg_latency_ms: Option<f64>,
    p95_latency_ms: Option<f64>,
    requests_limit_day: Option<i64>,
    requests_remaining_day: Option<i64>,
    saturation_pct: Option<f64>,
    last_status: Option<i32>,
    last_model_id: Option<String>,
    observed_at: Option<DateTime<Utc>>,
}

async fn admin_metrics_providers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AdminDaysQuery>,
) -> Result<Json<Vec<AdminProviderHealth>>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;
    let days = q.days.clamp(1, 90);

    let agg_rows = sqlx::query(
        r#"
        SELECT
            provider_name,
            COUNT(*)::bigint AS total_requests,
            COUNT(*) FILTER (WHERE upstream_status IS NULL OR upstream_status >= 400)::bigint AS failed_requests,
            AVG(total_duration_ms)::float8 AS avg_latency_ms,
            percentile_cont(0.95) WITHIN GROUP (ORDER BY total_duration_ms)::float8 AS p95_latency_ms
        FROM gateway_requests
        WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
          AND provider_name IS NOT NULL
        GROUP BY provider_name
        ORDER BY total_requests DESC
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // Latest rate-limit snapshot per provider (single row each, so fetch all).
    let snap_rows = sqlx::query(
        r#"
        SELECT provider_name, last_model_id, last_status,
               requests_limit_day, requests_remaining_day, observed_at
        FROM provider_snapshots
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut snaps: HashMap<String, (Option<i32>, Option<String>, Option<i64>, Option<i64>, Option<DateTime<Utc>>)> =
        HashMap::new();
    for row in snap_rows {
        let name: String = row.get("provider_name");
        snaps.insert(
            name,
            (
                row.get("last_status"),
                row.get("last_model_id"),
                row.get("requests_limit_day"),
                row.get("requests_remaining_day"),
                row.get("observed_at"),
            ),
        );
    }

    let out: Vec<AdminProviderHealth> = agg_rows
        .into_iter()
        .map(|row| {
            let name: String = row.get("provider_name");
            let total: i64 = row.get("total_requests");
            let failed: i64 = row.get("failed_requests");
            let (last_status, last_model_id, limit_day, remaining_day, observed_at) =
                snaps.get(&name).cloned().unwrap_or((None, None, None, None, None));
            let saturation_pct = match (limit_day, remaining_day) {
                (Some(limit), Some(remaining)) if limit > 0 => {
                    Some(((limit - remaining) as f64 / limit as f64) * 100.0)
                }
                _ => None,
            };
            AdminProviderHealth {
                provider_name: name,
                total_requests: total,
                failed_requests: failed,
                failure_rate: if total > 0 {
                    failed as f64 / total as f64
                } else {
                    0.0
                },
                avg_latency_ms: row.get("avg_latency_ms"),
                p95_latency_ms: row.get("p95_latency_ms"),
                requests_limit_day: limit_day,
                requests_remaining_day: remaining_day,
                saturation_pct,
                last_status,
                last_model_id,
                observed_at,
            }
        })
        .collect();

    Ok(Json(out))
}

// ── Admin: business / revenue metrics ─────────────────────────────────────

#[derive(Serialize)]
struct AdminRevenueDayPoint {
    date: String,
    mrr: f64,
    new_subs: i64,
    cancellations: i64,
    est_cost_usd: f64,
    margin: f64,
}

#[derive(Serialize)]
struct AdminTierSplit {
    tier: String,
    users: i64,
    mrr: f64,
}

#[derive(Serialize)]
struct AdminRevenueOverview {
    window_days: i64,
    current_mrr: f64,
    arpu: f64,
    paid_users: i64,
    churned_in_window: i64,
    new_subs_in_window: i64,
    est_cost_usd: f64,
    gross_margin_pct: f64,
    daily: Vec<AdminRevenueDayPoint>,
    tier_split: Vec<AdminTierSplit>,
}

/// Resolve per-tier monthly price (same logic as admin_metrics_overview).
fn tier_monthly_price(tier: &str, price_id: &str) -> f64 {
    // The *monthly* Stripe price IDs aren't needed here — we default to the
    // monthly USD price unless the price_id matches the *annual* plan.
    // Defaults reflect the current zWork pricing ($12 pro, $50 max).
    let pro_annual = std::env::var("STRIPE_PRICE_PRO_ANNUAL").unwrap_or_default();
    let max_annual = std::env::var("STRIPE_PRICE_MAX_ANNUAL").unwrap_or_default();
    let pro_price_monthly = std::env::var("PRO_PRICE_MONTHLY_USD")
        .ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(12.0);
    let pro_price_annual_monthly = std::env::var("PRO_PRICE_ANNUAL_MONTHLY_USD")
        .ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(10.0);
    let max_price_monthly = std::env::var("MAX_PRICE_MONTHLY_USD")
        .ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(50.0);
    let max_price_annual_monthly = std::env::var("MAX_PRICE_ANNUAL_MONTHLY_USD")
        .ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(41.67);
    match tier {
        "pro" => if price_id == pro_annual { pro_price_annual_monthly } else { pro_price_monthly },
        "max" => if price_id == max_annual { max_price_annual_monthly } else { max_price_monthly },
        _ => 0.0,
    }
}

/// Compute current MRR directly from Stripe. This is the source of truth —
// it handles discounts (e.g. 100%-off coupons) and annual/monthly normalization
// correctly, which a DB-only computation can't because we don't persist the
// Stripe discount object. Admin dashboard calls are infrequent (a human
// looking at a page), so a Stripe API call per request is fine.
///
/// Returns (mrr_usd_per_month, paid_subscriber_count).
async fn compute_current_mrr(state: &AppState) -> (f64, i64) {
    if state.stripe_secret_key.trim().is_empty() {
        return (0.0, 0);
    }

    let mut mrr = 0.0_f64;
    let mut paid = 0_i64;
    let mut has_more = true;
    let mut starting_after: Option<String> = None;

    // Page through all active subscriptions. Expand discount + price so we can
    // compute the effective monthly amount per sub in one pass.
    while has_more {
        let mut req = state
            .http_client
            .get(stripe_url("subscriptions"))
            .bearer_auth(&state.stripe_secret_key)
            .query(&[
                ("status", "active"),
                ("limit", "100"),
                ("expand[]", "data.discount.coupon"),
                ("expand[]", "data.items.data.price"),
            ]);
        if let Some(sa) = &starting_after {
            req = req.query(&[("starting_after", sa.as_str())]);
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                warn!("Stripe MRR query failed: {e}");
                return (0.0, 0);
            }
        };
        if !resp.status().is_success() {
            warn!("Stripe MRR query non-2xx: {}", resp.status());
            return (0.0, 0);
        }
        let body: Value = match resp.json_capped(http_body::API).await {
            Ok(v) => v,
            Err(e) => {
                warn!("Stripe MRR query json decode failed: {e}");
                return (0.0, 0);
            }
        };

        let subs = body.get("data").and_then(|v| v.as_array());
        if let Some(subs) = subs {
            for sub in subs {
                // Effective monthly amount = unit_amount (cents) / 100, normalized
                // to monthly by the recurring interval, then discounted.
                let item = sub
                    .get("items")
                    .and_then(|i| i.get("data"))
                    .and_then(|d| d.as_array())
                    .and_then(|d| d.first());
                let price = item.and_then(|i| i.get("price"));
                let unit_amount = price
                    .and_then(|p| p.get("unit_amount"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let interval = price
                    .and_then(|p| p.get("recurring"))
                    .and_then(|r| r.get("interval"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("month");
                let interval_count = price
                    .and_then(|p| p.get("recurring"))
                    .and_then(|r| r.get("interval_count"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1)
                    .max(1) as f64;

                // unit_amount is charged once per `interval_count` intervals
                // (e.g. $30 every 3 months is $10/month), so divide by it.
                let per_interval = (unit_amount as f64 / 100.0) / interval_count;
                let monthly_gross = match interval {
                    "year" => per_interval / 12.0,
                    "week" => per_interval * (52.0 / 12.0),
                    "day" => per_interval * (365.0 / 12.0),
                    _ => per_interval, // month + anything else
                };

                // Apply discount if present.
                let mut effective = monthly_gross;
                if let Some(coupon) = sub
                    .get("discount")
                    .and_then(|d| d.get("coupon"))
                {
                    if let Some(pct) = coupon.get("percent_off").and_then(|v| v.as_f64()) {
                        effective = effective * (1.0 - pct / 100.0);
                    } else if let Some(amt_off) = coupon
                        .get("amount_off")
                        .and_then(|v| v.as_i64())
                    {
                        // amount_off is a one-time discount in cents; for MRR
                        // we treat a `forever` duration as reducing every
                        // billing cycle, otherwise ignore (one-shot).
                        let duration = coupon
                            .get("duration")
                            .and_then(|v| v.as_str())
                            .unwrap_or("once");
                        if duration == "forever" {
                            effective = (effective - amt_off as f64 / 100.0).max(0.0);
                        }
                    }
                }

                mrr += effective;
                paid += 1;
            }
        }

        has_more = body.get("has_more").and_then(|v| v.as_bool()).unwrap_or(false);
        if has_more {
            // The last sub's id is the cursor for the next page.
            starting_after = body
                .get("data")
                .and_then(|d| d.as_array())
                .and_then(|a| a.last())
                .and_then(|s| s.get("id"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if starting_after.is_none() {
                break;
            }
        }
    }

    ((mrr * 100.0).round() / 100.0, paid)
}

async fn admin_metrics_revenue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AdminDaysQuery>,
) -> Result<Json<AdminRevenueOverview>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;
    let days = q.days.clamp(1, 365);

    let total_users: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM app_users")
            .fetch_one(&state.db)
            .await
            .unwrap_or(0);
    let (current_mrr, paid_users) = compute_current_mrr(&state).await;
    let arpu = if total_users > 0 { current_mrr / total_users as f64 } else { 0.0 };

    // New subs + cancellations within the window, from lifecycle columns.
    let new_subs_in_window: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM app_users WHERE subscription_started_at IS NOT NULL AND subscription_started_at > NOW() - ($1 || ' days')::INTERVAL"#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    let churned_in_window: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM app_users WHERE subscription_ended_at IS NOT NULL AND subscription_ended_at > NOW() - ($1 || ' days')::INTERVAL"#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    // Estimated provider cost across the window.
    let est_cost_usd: f64 = sqlx::query_scalar(
        r#"SELECT COALESCE(SUM(estimated_cost_usd), 0)::float8 FROM gateway_requests WHERE created_at > NOW() - ($1 || ' days')::INTERVAL"#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0.0);
    // Compare like with like: revenue earned over the window (MRR prorated to
    // `days`) against cost over the same window. Using a month of MRR against
    // a 7-day or 365-day cost made the margin swing with the window size.
    let revenue_in_window = current_mrr * days as f64 / 30.0;
    let gross_margin_pct = if revenue_in_window > 0.0 {
        ((revenue_in_window - est_cost_usd) / revenue_in_window * 100.0).max(-100.0)
    } else {
        0.0
    };

    // Daily series: MRR estimate is point-in-time per day (approximation — we
    // don't have historical MRR snapshots, so we approximate MRR on day D as
    // sum of prices for users whose subscription_started_at <= D and (no
    // subscription_ended_at OR subscription_ended_at > D)). Cost + churn +
    // new-subs are exact daily counts.
    let daily_rows = sqlx::query(
        r#"
        WITH days AS (
          SELECT generate_series(
            DATE(NOW() - ($1 || ' days')::INTERVAL),
            DATE(NOW()),
            '1 day'
          ) AS d
        ),
        cost AS (
          SELECT DATE(created_at) AS d,
                 COALESCE(SUM(estimated_cost_usd), 0)::float8 AS cost
          FROM gateway_requests
          WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
          GROUP BY DATE(created_at)
        ),
        new_subs AS (
          SELECT DATE(subscription_started_at) AS d, COUNT(*)::bigint AS n
          FROM app_users
          WHERE subscription_started_at IS NOT NULL
            AND subscription_started_at > NOW() - ($1 || ' days')::INTERVAL
          GROUP BY DATE(subscription_started_at)
        ),
        cancels AS (
          SELECT DATE(subscription_ended_at) AS d, COUNT(*)::bigint AS n
          FROM app_users
          WHERE subscription_ended_at IS NOT NULL
            AND subscription_ended_at > NOW() - ($1 || ' days')::INTERVAL
          GROUP BY DATE(subscription_ended_at)
        )
        SELECT
          d.d::date AS date,
          COALESCE(cost.cost, 0)::float8 AS cost,
          COALESCE(new_subs.n, 0)::bigint AS new_subs,
          COALESCE(cancels.n, 0)::bigint AS cancels
        FROM days d
        LEFT JOIN cost ON cost.d = d.d
        LEFT JOIN new_subs ON new_subs.d = d.d
        LEFT JOIN cancels ON cancels.d = d.d
        ORDER BY d.d
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut daily: Vec<AdminRevenueDayPoint> = Vec::new();
    for row in daily_rows {
        let date: NaiveDate = row.get("date");
        let cost: f64 = row.get("cost");
        let new_subs: i64 = row.get("new_subs");
        let cancels: i64 = row.get("cancels");
        // Approximate day-D revenue as a 30th of current MRR (best-effort since
        // we lack historical snapshots). Subtracting a day's cost from the full
        // monthly MRR mixed units and made every day look profitable.
        let margin = current_mrr / 30.0 - cost;
        daily.push(AdminRevenueDayPoint {
            date: date.to_string(),
            mrr: current_mrr,
            new_subs,
            cancellations: cancels,
            est_cost_usd: (cost * 100.0).round() / 100.0,
            margin: (margin * 100.0).round() / 100.0,
        });
    }

    // Tier split (current snapshot).
    let tier_rows = sqlx::query(
        r#"
        SELECT tier,
               COUNT(*)::bigint AS users,
               COUNT(*) FILTER (WHERE subscription_status = 'active' AND subscription_id IS NOT NULL) AS active
        FROM app_users
        GROUP BY tier
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let tier_split: Vec<AdminTierSplit> = tier_rows
        .into_iter()
        .map(|row| {
            let tier: String = row.get("tier");
            let users: i64 = row.get("users");
            let active: i64 = row.get("active");
            // approximate tier MRR contribution: active count * tier price
            let tier_mrr = match tier.as_str() {
                "pro" => active as f64 * tier_monthly_price("pro", ""),
                "max" => active as f64 * tier_monthly_price("max", ""),
                _ => 0.0,
            };
            AdminTierSplit { tier, users, mrr: tier_mrr }
        })
        .collect();

    Ok(Json(AdminRevenueOverview {
        window_days: days,
        current_mrr,
        arpu,
        paid_users,
        churned_in_window,
        new_subs_in_window,
        est_cost_usd: (est_cost_usd * 100.0).round() / 100.0,
        gross_margin_pct,
        daily,
        tier_split,
    }))
}

// ── Admin: engagement metrics ─────────────────────────────────────────────

#[derive(Serialize)]
struct AdminEngagementDayPoint {
    date: String,
    dau: i64,
    new_users: i64,
    returning: i64,
    requests: i64,
    tokens: i64,
}

#[derive(Serialize)]
struct AdminEngagementOverview {
    window_days: i64,
    dau_today: i64,
    wau: i64,
    mau: i64,
    stickiness_pct: f64,
    new_users_in_window: i64,
    daily: Vec<AdminEngagementDayPoint>,
    top_active_users: Vec<AdminUserRow>,
}

async fn admin_metrics_engagement(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AdminDaysQuery>,
) -> Result<Json<AdminEngagementOverview>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;
    let days = q.days.clamp(1, 90);

    let dau_today: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(DISTINCT user_id)::bigint FROM gateway_requests WHERE created_at > NOW() - INTERVAL '1 day'"#,
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    let wau: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(DISTINCT user_id)::bigint FROM gateway_requests WHERE created_at > NOW() - INTERVAL '7 days'"#,
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    let mau: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(DISTINCT user_id)::bigint FROM gateway_requests WHERE created_at > NOW() - INTERVAL '30 days'"#,
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    let stickiness_pct = if mau > 0 { (dau_today as f64 / mau as f64) * 100.0 } else { 0.0 };
    let new_users_in_window: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM app_users WHERE created_at > NOW() - ($1 || ' days')::INTERVAL"#,
    )
    .bind(days)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    // Daily DAU + new users (signed up that day) + returning = dau - new.
    let daily_rows = sqlx::query(
        r#"
        WITH dau AS (
          SELECT DATE(created_at) AS d,
                 COUNT(DISTINCT user_id)::bigint AS dau,
                 COUNT(*)::bigint AS requests,
                 COALESCE(SUM(total_tokens), 0)::bigint AS tokens
          FROM gateway_requests
          WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
          GROUP BY DATE(created_at)
        ),
        newu AS (
          SELECT DATE(created_at) AS d, COUNT(*)::bigint AS n
          FROM app_users
          WHERE created_at > NOW() - ($1 || ' days')::INTERVAL
          GROUP BY DATE(created_at)
        )
        SELECT d.d::date AS date,
               COALESCE(dau.dau, 0)::bigint AS dau,
               COALESCE(dau.requests, 0)::bigint AS requests,
               COALESCE(dau.tokens, 0)::bigint AS tokens,
               COALESCE(newu.n, 0)::bigint AS new_users
        FROM generate_series(
          DATE(NOW() - ($1 || ' days')::INTERVAL),
          DATE(NOW()),
          '1 day'
        ) AS d(d)
        LEFT JOIN dau ON dau.d = d.d
        LEFT JOIN newu ON newu.d = d.d
        ORDER BY d.d
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let daily: Vec<AdminEngagementDayPoint> = daily_rows
        .into_iter()
        .map(|row| {
            let date: NaiveDate = row.get("date");
            let dau: i64 = row.get("dau");
            let new_users: i64 = row.get("new_users");
            AdminEngagementDayPoint {
                date: date.to_string(),
                dau,
                new_users,
                returning: (dau - new_users).max(0),
                requests: row.get("requests"),
                tokens: row.get("tokens"),
            }
        })
        .collect();

    // Top active users in window — reuse the same row shape as list_users.
    let top_rows = sqlx::query(
        r#"
        SELECT
            u.user_id, u.email, u.name, u.tier, u.created_at,
            MAX(g.created_at) AS last_activity,
            COUNT(g.id)::bigint AS total_requests,
            COALESCE(SUM(g.prompt_tokens), 0)::bigint AS total_prompt_tokens,
            COALESCE(SUM(g.completion_tokens), 0)::bigint AS total_completion_tokens,
            COALESCE(SUM(g.estimated_cost_usd), 0)::float8 AS cost,
            COUNT(DISTINCT g.run_id)::bigint AS runs,
            COUNT(DISTINCT g.run_id) FILTER (WHERE g.run_trigger = 'schedule')::bigint AS scheduled_runs,
            (ARRAY_AGG(g.app_version ORDER BY g.created_at DESC) FILTER (WHERE COALESCE(g.app_version, '') <> ''))[1] AS app_version,
            u.stripe_customer_id, u.subscription_status
        FROM app_users u
        JOIN gateway_requests g ON u.user_id = g.user_id
        WHERE g.created_at > NOW() - ($1 || ' days')::INTERVAL
        GROUP BY u.user_id, u.email, u.name, u.tier, u.created_at, u.stripe_customer_id, u.subscription_status
        ORDER BY total_requests DESC
        LIMIT 10
        "#,
    )
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    // Counts here are for the window, not lifetime.
    let top_active_users: Vec<AdminUserRow> = top_rows
        .into_iter()
        .map(|row| {
            let cost: f64 = row.get("cost");
            AdminUserRow {
                user_id: row.get("user_id"),
                email: row.get("email"),
                name: row.get("name"),
                tier: row.get("tier"),
                created_at: row.get("created_at"),
                last_activity: row.get("last_activity"),
                total_requests: row.get("total_requests"),
                total_prompt_tokens: row.get("total_prompt_tokens"),
                total_completion_tokens: row.get("total_completion_tokens"),
                estimated_cost_usd: (cost * 10_000.0).round() / 10_000.0,
                stripe_customer_id: row.get("stripe_customer_id"),
                subscription_status: row.get("subscription_status"),
                runs_30d: row.get("runs"),
                scheduled_runs_30d: row.get("scheduled_runs"),
                app_version: row.get("app_version"),
                free_pro_until: None,
                free_pro_note: None,
                team_access_at: None,
            }
        })
        .collect();

    Ok(Json(AdminEngagementOverview {
        window_days: days,
        dau_today,
        wau,
        mau,
        stickiness_pct,
        new_users_in_window,
        daily,
        top_active_users,
    }))
}

// ── Admin: live activity ──────────────────────────────────────────────────

#[derive(Serialize)]
struct AdminRecentRequest {
    id: String,
    user_email: Option<String>,
    user_name: Option<String>,
    provider_name: Option<String>,
    model_id: Option<String>,
    upstream_status: Option<i32>,
    total_duration_ms: Option<i64>,
    total_tokens: Option<i64>,
    created_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct AdminLiveOverview {
    active_users_5m: i64,
    requests_5m: i64,
    tokens_5m: i64,
    requests_per_min: f64,
    recent: Vec<AdminRecentRequest>,
}

async fn admin_metrics_live(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AdminLiveOverview>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;

    let active_users_5m: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(DISTINCT user_id)::bigint FROM gateway_requests WHERE created_at > NOW() - INTERVAL '5 minutes'"#,
    )
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    let stats: (i64, i64) = sqlx::query_as(
        r#"SELECT COUNT(*)::bigint, COALESCE(SUM(total_tokens), 0)::bigint FROM gateway_requests WHERE created_at > NOW() - INTERVAL '5 minutes'"#,
    )
    .fetch_one(&state.db)
    .await
    .map(|(c, t): (i64, i64)| (c, t))
    .unwrap_or((0, 0));
    let requests_5m = stats.0;
    let tokens_5m = stats.1;
    let requests_per_min = requests_5m as f64 / 5.0;

    let recent_rows = sqlx::query(
        r#"
        SELECT g.id, u.email, u.name, g.provider_name, g.model_id,
               g.upstream_status, g.total_duration_ms, g.total_tokens, g.created_at
        FROM gateway_requests g
        LEFT JOIN app_users u ON u.user_id = g.user_id
        ORDER BY g.created_at DESC
        LIMIT 50
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let recent: Vec<AdminRecentRequest> = recent_rows
        .into_iter()
        .map(|row| AdminRecentRequest {
            id: row.get::<uuid::Uuid, _>("id").to_string(),
            user_email: row.get("email"),
            user_name: row.get("name"),
            provider_name: row.get("provider_name"),
            model_id: row.get("model_id"),
            upstream_status: row.get("upstream_status"),
            total_duration_ms: row.get("total_duration_ms"),
            total_tokens: row.get("total_tokens"),
            created_at: row.get("created_at"),
        })
        .collect();

    Ok(Json(AdminLiveOverview {
        active_users_5m,
        requests_5m,
        tokens_5m,
        requests_per_min,
        recent,
    }))
}

#[derive(Deserialize)]
struct AdminPasswordRequest {
    password: String,
}

#[derive(Serialize)]
struct AdminPasswordResponse {
    token: String,
    email: String,
    expires_at: DateTime<Utc>,
}

// ── Admin token helpers ───────────────────────────────────────────────────
//
// Tokens are HMAC-SHA256 signed and stateless on the read path, but we persist
// a SHA-256 hash of each issued token in `admin_sessions` so individual sessions
// can be revoked and we can track last_used_at. Token format:
//
//     admin_<base64url(payload_json)>.<base64url(hmac_sig)>
//
// payload = { "email": "...", "iat": <unix_secs>, "exp": <unix_secs>,
//             "sid": "<8-char session id>" }

const ADMIN_TOKEN_PREFIX: &str = "admin_";

/// Base64url encode without padding (URL-safe, no '=' chars).
fn b64url_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Base64url decode, tolerant of missing padding.
fn b64url_decode(input: &str) -> Result<Vec<u8>, StatusCode> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(input)
        .map_err(|_| StatusCode::UNAUTHORIZED)
}

/// Resolve the HMAC signing key. Falls back to deriving from ADMIN_PASSWORD if
// ADMIN_TOKEN_SECRET is unset so dev keeps working — logged as a warning.
fn admin_signing_key(state: &AppState) -> Vec<u8> {
    if !state.admin_token_secret.is_empty() {
        return state.admin_token_secret.as_bytes().to_vec();
    }
    warn!("ADMIN_TOKEN_SECRET is unset; deriving signing key from ADMIN_PASSWORD. Set ADMIN_TOKEN_SECRET in production.");
    let pw = std::env::var("ADMIN_PASSWORD").unwrap_or_default();
    let mut key = b"zwork-admin-fallback::".to_vec();
    key.extend_from_slice(pw.as_bytes());
    key
}

/// SHA-256 of a token, hex-encoded — what we persist as the session PK.
fn hash_token(token: &str) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

/// Mint a signed admin token for `email` and persist its hash. Returns the
/// raw token to hand back to the caller, plus the expiry.
async fn mint_admin_token(
    state: &AppState,
    email: &str,
) -> Result<(String, DateTime<Utc>), StatusCode> {
    let now = Utc::now();
    let expires_at = now + Duration::hours(state.admin_token_ttl_hours);
    let sid = Uuid::new_v4().simple().to_string();
    let sid: String = sid.chars().take(12).collect();

    let payload = serde_json::json!({
        "email": email,
        "iat": now.timestamp(),
        "exp": expires_at.timestamp(),
        "sid": sid,
    });
    let payload_bytes = serde_json::to_vec(&payload).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let payload_b64 = b64url_encode(&payload_bytes);

    let mut mac = Hmac::<Sha256>::new_from_slice(&admin_signing_key(state))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    mac.update(payload_b64.as_bytes());
    let sig = b64url_encode(&mac.finalize().into_bytes());

    let token = format!("{ADMIN_TOKEN_PREFIX}{payload_b64}.{sig}");

    // Persist the hash so we can revoke + track usage.
    let token_hash = hash_token(&token);
    sqlx::query(
        r#"
        INSERT INTO admin_sessions (token_hash, email, expires_at)
        VALUES ($1, $2, $3)
        "#,
    )
    .bind(&token_hash)
    .bind(email)
    .bind(expires_at)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok((token, expires_at))
}

/// Verify a raw admin token: correct signature, not expired, and present +
/// non-revoked in `admin_sessions`. Returns the actor email. Bumps
/// last_used_at on success.
///
/// Returns `Ok(None)` if `raw` is not an admin-shaped token (caller should try
/// the next auth path) and `Err(UNAUTHORIZED)` if it is admin-shaped but bad.
async fn verify_admin_token(
    state: &AppState,
    raw: &str,
) -> Result<Option<String>, StatusCode> {
    let body = match raw.strip_prefix(ADMIN_TOKEN_PREFIX) {
        Some(rest) => rest,
        None => return Ok(None),
    };

    let (payload_b64, sig_b64) = match body.rsplit_once('.') {
        Some((p, s)) => (p, s),
        None => return Err(StatusCode::UNAUTHORIZED),
    };

    // Recompute + compare signature in constant time.
    let mut mac = Hmac::<Sha256>::new_from_slice(&admin_signing_key(state))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    mac.update(payload_b64.as_bytes());
    mac.verify_slice(&b64url_decode(sig_b64)?)
        .map_err(|_| StatusCode::UNAUTHORIZED)?;

    let payload_bytes = b64url_decode(payload_b64)?;
    let payload: serde_json::Value =
        serde_json::from_slice(&payload_bytes).map_err(|_| StatusCode::UNAUTHORIZED)?;

    let exp = payload
        .get("exp")
        .and_then(|v| v.as_i64())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if Utc::now().timestamp() >= exp {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let email = payload
        .get("email")
        .and_then(|v| v.as_str())
        .ok_or(StatusCode::UNAUTHORIZED)?
        .to_string();

    // Session must exist + not be revoked.
    let token_hash = hash_token(&format!("{ADMIN_TOKEN_PREFIX}{body}"));
    let row = sqlx::query(
        r#"SELECT revoked_at FROM admin_sessions WHERE token_hash = $1"#,
    )
    .bind(&token_hash)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    match row {
        Some(row) => {
            let revoked_at: Option<DateTime<Utc>> = row.get("revoked_at");
            if revoked_at.is_some() {
                return Err(StatusCode::UNAUTHORIZED);
            }
            let _ = sqlx::query(
                r#"UPDATE admin_sessions SET last_used_at = NOW() WHERE token_hash = $1"#,
            )
            .bind(&token_hash)
            .execute(&state.db)
            .await;
            Ok(Some(email))
        }
        None => Err(StatusCode::UNAUTHORIZED),
    }
}

/// Append a row to the admin audit log. Best-effort: never fails the caller.
async fn audit_admin_action(
    state: &AppState,
    actor_email: Option<&str>,
    action: &str,
    target_user_id: Option<&str>,
    metadata: Option<serde_json::Value>,
) {
    let _ = sqlx::query(
        r#"
        INSERT INTO admin_audit_log (actor_email, action, target_user_id, metadata)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(actor_email)
    .bind(action)
    .bind(target_user_id)
    .bind(metadata)
    .execute(&state.db)
    .await;
}

async fn admin_verify_password(
    State(state): State<AppState>,
    Json(body): Json<AdminPasswordRequest>,
) -> Result<Json<AdminPasswordResponse>, StatusCode> {
    // Fail closed: never fall back to a compiled-in default password. If the
    // operator hasn't configured a sufficiently strong ADMIN_PASSWORD, admin
    // login is disabled entirely rather than accepting a guessable default.
    let admin_password = match std::env::var("ADMIN_PASSWORD") {
        Ok(pw) if pw.len() >= 16 => pw,
        _ => {
            warn!("ADMIN_PASSWORD is unset or shorter than 16 chars; admin login is disabled.");
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
    };

    // Constant-time comparison: compare byte-by-byte without short-circuit.
    let submitted = body.password.as_bytes();
    let expected = admin_password.as_bytes();
    if submitted.len() != expected.len()
        || submitted
            .iter()
            .zip(expected.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            != 0
    {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let email = state
        .owner_emails
        .first()
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
        .clone();

    let (token, expires_at) = mint_admin_token(&state, &email).await?;
    audit_admin_action(
        &state,
        Some(&email),
        "admin_login",
        None,
        None,
    )
    .await;

    Ok(Json(AdminPasswordResponse {
        token,
        email,
        expires_at,
    }))
}

async fn admin_logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let raw = match read_bearer_token(&headers) {
        Some(t) => t,
        None => return Err(StatusCode::UNAUTHORIZED),
    };
    let email = verify_admin_token(&state, &raw)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let token_hash = hash_token(&raw);
    let _ = sqlx::query(
        r#"UPDATE admin_sessions SET revoked_at = NOW() WHERE token_hash = $1 AND revoked_at IS NULL"#,
    )
    .bind(&token_hash)
    .execute(&state.db)
    .await;
    audit_admin_action(&state, Some(&email), "admin_logout", None, None).await;
    Ok(StatusCode::OK)
}

#[derive(Deserialize)]
struct AdminAuditQuery {
    #[serde(default = "default_audit_limit")]
    limit: i64,
}

fn default_audit_limit() -> i64 {
    200
}

#[derive(Serialize)]
struct AdminAuditRow {
    id: Uuid,
    actor_email: Option<String>,
    action: String,
    target_user_id: Option<String>,
    metadata: Option<Value>,
    created_at: DateTime<Utc>,
}

async fn admin_audit_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AdminAuditQuery>,
) -> Result<Json<Vec<AdminAuditRow>>, StatusCode> {
    let _owner = ensure_owner_or_service(&state, &headers).await?;
    let limit = q.limit.clamp(1, 1000);

    let rows = sqlx::query(
        r#"
        SELECT id, actor_email, action, target_user_id, metadata, created_at
        FROM admin_audit_log
        ORDER BY created_at DESC
        LIMIT $1
        "#,
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let out: Vec<AdminAuditRow> = rows
        .into_iter()
        .map(|row| AdminAuditRow {
            id: row.get("id"),
            actor_email: row.get("actor_email"),
            action: row.get("action"),
            target_user_id: row.get("target_user_id"),
            metadata: row.get("metadata"),
            created_at: row.get("created_at"),
        })
        .collect();

    Ok(Json(out))
}

// ── Composio proxy handlers ──

async fn composio_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, String)> {
    let configured = !state.composio_api_key.is_empty();

    // Try to resolve the user so we can return connected-app info.
    // If auth fails we still return basic availability so the desktop
    // sidecar knows the server is configured.
    let mut connected_apps: Vec<String> = Vec::new();
    let mut tool_count: u64 = 0;
    let mut user_id = String::new();

    if let Ok(access) = ensure_gateway_access(&state, &headers).await {
        if let Ok(Some(user)) = resolve_app_user(&state, access).await {
            user_id = user.user_id.clone();
            // Query connected accounts for this user
            if configured && !user_id.is_empty() {
                let url = format!(
                    "{}/connected_accounts?user_ids={}",
                    COMPOSIO_BASE_URL,
                    urlencoding::encode(&user_id)
                );
                if let Ok(resp) = state
                    .http_client
                    .get(&url)
                    .headers(composio_request_headers(&state.composio_api_key))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.json_capped::<Value>(http_body::API).await {
                            let items = body
                                .get("items")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            for acc in &items {
                                let status = acc
                                    .get("status")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or("");
                                if status == "ACTIVE" {
                                    let app_id = acc
                                        .get("toolkit")
                                        .and_then(|t| t.get("slug"))
                                        .and_then(|s| s.as_str())
                                        .unwrap_or("")
                                        .to_lowercase();
                                    if !app_id.is_empty() && !connected_apps.contains(&app_id) {
                                        connected_apps.push(app_id);
                                    }
                                }
                            }
                            tool_count = items.len() as u64;
                        }
                    }
                }
            }
        }
    }

    Ok(Json(serde_json::json!({
        "enabled": configured,
        "configured": configured,
        "available": configured,
        "connected_apps": connected_apps,
        "tool_count": tool_count,
        "user_id": user_id
    })))
}

async fn composio_accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, String)> {
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|s| (s, "access_denied".into()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|s| (s, "user_lookup_failed".into()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".into()))?;

    if state.composio_api_key.is_empty() {
        return Ok(Json(serde_json::json!({"accounts": []})));
    }

    let url = format!(
        "{}/connected_accounts?user_ids={}",
        COMPOSIO_BASE_URL,
        urlencoding::encode(&user.user_id)
    );
    let resp = state
        .http_client
        .get(&url)
        .headers(composio_request_headers(&state.composio_api_key))
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_unreachable".into()))?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let body = resp.error_text().await;
        tracing::warn!("Composio accounts failed: {} {}", status, body);
        return Err((StatusCode::BAD_GATEWAY, "composio_accounts_failed".into()));
    }

    let composio_body: Value = resp
        .json_capped(http_body::API)
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_invalid_response".into()))?;

    let items = composio_body
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let app_display_map = composio_app_display_map();
    let accounts: Vec<Value> = items
        .iter()
        .map(|acc| {
            let app_id = acc
                .get("toolkit")
                .and_then(|t| t.get("slug"))
                .and_then(|s| s.as_str())
                .or_else(|| acc.get("appUniqueId").and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_lowercase();
            let status = acc
                .get("status")
                .and_then(|s| s.as_str())
                .unwrap_or("UNKNOWN")
                .to_string();
            let account_id = acc
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let display = app_display_map.get(&app_id);
            serde_json::json!({
                "app": app_id,
                "status": status,
                "account_id": account_id,
                "app_name": display.map(|d| d.0.clone()).unwrap_or_else(|| app_id.clone()),
                "icon": display.map(|d| d.1.clone()).unwrap_or("plug".into()),
                "color": display.map(|d| d.2.clone()).unwrap_or("#6B7280".into()),
            })
        })
        .collect();

    Ok(Json(serde_json::json!({"accounts": accounts})))
}

async fn composio_connect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ComposioConnectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|s| (s, "access_denied".into()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|s| (s, "user_lookup_failed".into()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".into()))?;

    if state.composio_api_key.is_empty() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "composio_not_configured".into()));
    }

    let app_slug = body.app.trim().to_lowercase();
    if app_slug.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "app_required".into()));
    }

    // Step 1: get auth_config_id
    let auth_configs_url = format!(
        "{}/auth_configs?toolkit_slug={}",
        COMPOSIO_BASE_URL,
        urlencoding::encode(&app_slug)
    );
    let auth_configs_resp = state
        .http_client
        .get(&auth_configs_url)
        .headers(composio_request_headers(&state.composio_api_key))
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_unreachable".into()))?;

    if !auth_configs_resp.status().is_success() {
        return Err((StatusCode::BAD_GATEWAY, "composio_auth_config_failed".into()));
    }

    let auth_configs_body: Value = auth_configs_resp
        .json_capped(http_body::API)
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_invalid_response".into()))?;

    let auth_config_id = auth_configs_body
        .get("items")
        .and_then(|items| items.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("id"))
        .and_then(|id| id.as_str())
        .unwrap_or("")
        .to_string();

    let auth_config_id = if auth_config_id.is_empty() {
        create_managed_auth_config(&state, &app_slug)
            .await
            .ok_or((StatusCode::NOT_FOUND, "composio_auth_config_not_found".into()))?
    } else {
        auth_config_id
    };

    // Step 2: get OAuth link
    let link_url = format!("{}/connected_accounts/link", COMPOSIO_BASE_URL);
    let link_body = serde_json::json!({
        "user_id": user.user_id,
        "auth_config_id": auth_config_id,
        "redirect_url": "https://api.tryzwork.app/api/composio/callback"
    });

    let link_resp = state
        .http_client
        .post(&link_url)
        .headers(composio_request_headers(&state.composio_api_key))
        .json(&link_body)
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_link_failed".into()))?;

    if !link_resp.status().is_success() {
        let status = link_resp.status().as_u16();
        let text = link_resp.error_text().await;
        tracing::warn!("Composio link failed: {} {}", status, text);
        return Err((
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            "composio_link_failed".into(),
        ));
    }

    let link_data: Value = link_resp
        .json_capped(http_body::SMALL)
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_invalid_link_response".into()))?;

    let redirect_url = link_data
        .get("redirect_url")
        .or_else(|| link_data.get("connection_url"))
        .or_else(|| link_data.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    Ok(Json(serde_json::json!({"url": redirect_url})))
}

async fn composio_disconnect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ComposioDisconnectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|s| (s, "access_denied".into()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|s| (s, "user_lookup_failed".into()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".into()))?;

    if state.composio_api_key.is_empty() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "composio_not_configured".into()));
    }

    let url = format!(
        "{}/connected_accounts?user_ids={}",
        COMPOSIO_BASE_URL,
        urlencoding::encode(&user.user_id)
    );
    let resp = state
        .http_client
        .get(&url)
        .headers(composio_request_headers(&state.composio_api_key))
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_unreachable".into()))?;

    let composio_body: Value = resp
        .json_capped(http_body::API)
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_invalid_response".into()))?;

    let app_slug = body.app.trim().to_lowercase();
    let items = composio_body
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut remaining_apps: Vec<String> = Vec::new();
    for acc in &items {
        let acc_app = acc
            .get("toolkit")
            .and_then(|t| t.get("slug"))
            .and_then(|s| s.as_str())
            .or_else(|| acc.get("appUniqueId").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_lowercase();
        if acc_app == app_slug {
            let account_id = acc.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let delete_url = format!(
                "{}/connected_accounts/{}",
                COMPOSIO_BASE_URL,
                urlencoding::encode(account_id)
            );
            let _ = state
                .http_client
                .delete(&delete_url)
                .headers(composio_request_headers(&state.composio_api_key))
                .send()
                .await;
        } else if acc
            .get("status")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            == "ACTIVE"
        {
            remaining_apps.push(acc_app);
        }
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "connected_apps": remaining_apps
    })))
}

async fn composio_apps() -> Json<Value> {
    let display_map = composio_app_display_map();
    let app_ids = [
        "gmail", "googlecalendar", "slack", "notion", "googledrive",
        "github", "jira", "trello", "todoist", "linear", "asana", "hubspot",
        "outlook", "one_drive", "excel", "microsoft_teams", "quickbooks", "xero",
    ];
    let apps: Vec<Value> = app_ids
        .iter()
        .filter_map(|id| {
            display_map.get(*id).map(|(name, icon, color)| {
                serde_json::json!({"id": id, "name": name, "icon": icon, "color": color})
            })
        })
        .collect();
    Json(serde_json::json!({"apps": apps}))
}

/// Apps zWork has its own sign-in for, so they stay in the catalogue even
/// where Composio has no managed one (Xero).
fn zwork_auth_apps() -> &'static [&'static str] {
    &[
        "gmail", "googlecalendar", "slack", "notion", "googledrive", "github", "jira", "trello",
        "todoist", "linear", "asana", "hubspot", "outlook", "one_drive", "excel",
        "microsoft_teams", "quickbooks", "xero",
    ]
}

/// One Composio toolkit in the shape the desktop storefront reads, or None
/// when a person couldn't connect it in one step.
fn catalog_entry(t: &Value) -> Option<Value> {
    let slug = t.get("slug")?.as_str()?.to_lowercase();
    let no_auth = t.get("no_auth").and_then(|v| v.as_bool()).unwrap_or(false);
    let local = t.get("is_local_toolkit").and_then(|v| v.as_bool()).unwrap_or(false);
    let managed = t
        .get("composio_managed_auth_schemes")
        .and_then(|v| v.as_array())
        .is_some_and(|a| !a.is_empty());
    if slug.is_empty() || no_auth || local || !(managed || zwork_auth_apps().contains(&slug.as_str())) {
        return None;
    }
    let meta = t.get("meta").cloned().unwrap_or(Value::Null);
    let categories: Vec<Value> = meta
        .get("categories")
        .and_then(|c| c.as_array())
        .map(|a| a.iter().filter_map(|c| c.get("name").cloned()).collect())
        .unwrap_or_default();
    let logo = meta
        .get("logo")
        .and_then(|l| l.as_str())
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://logos.composio.dev/api/{slug}"));
    Some(serde_json::json!({
        "slug": slug,
        "name": t.get("name").cloned().unwrap_or(Value::String(slug.clone())),
        "description": meta.get("description").cloned().unwrap_or(Value::String(String::new())),
        "logo": logo,
        "categories": categories,
        "auth": t.get("auth_schemes").cloned().unwrap_or(Value::Array(vec![])),
        "tools": meta.get("tools_count").cloned().unwrap_or(Value::from(0)),
    }))
}

static COMPOSIO_CATALOG: std::sync::Mutex<Option<(std::time::Instant, Value)>> = std::sync::Mutex::new(None);

/// `GET /api/composio/catalog`: Composio's Toolkit Catalog API, trimmed to
/// apps people can connect, for the desktop Connectors storefront. The
/// catalogue isn't per user, so one copy is shared for six hours.
async fn composio_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, String)> {
    ensure_gateway_access(&state, &headers)
        .await
        .map_err(|s| (s, "access_denied".into()))?;
    if state.composio_api_key.is_empty() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "composio_not_configured".into()));
    }
    if let Some((at, v)) = COMPOSIO_CATALOG.lock().ok().and_then(|c| c.clone()) {
        if at.elapsed() < std::time::Duration::from_secs(6 * 60 * 60) {
            return Ok(Json(v));
        }
    }
    let mut toolkits: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..10 {
        let mut url = format!("{}/toolkits?limit=1000", COMPOSIO_BASE_URL);
        if let Some(c) = &cursor {
            url.push_str(&format!("&cursor={}", urlencoding::encode(c)));
        }
        let resp = state
            .http_client
            .get(&url)
            .headers(composio_request_headers(&state.composio_api_key))
            .send()
            .await
            .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_unreachable".into()))?;
        if !resp.status().is_success() {
            return Err((StatusCode::BAD_GATEWAY, "composio_catalog_failed".into()));
        }
        let page: Value = resp
            .json_capped(http_body::API)
            .await
            .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_invalid_response".into()))?;
        if let Some(items) = page.get("items").and_then(|v| v.as_array()) {
            toolkits.extend(items.iter().filter_map(catalog_entry));
        }
        cursor = page
            .get("next_cursor")
            .and_then(|c| c.as_str())
            .filter(|c| !c.is_empty())
            .map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    toolkits.sort_by_key(|t| t["name"].as_str().unwrap_or_default().to_lowercase());
    let body = serde_json::json!({ "toolkits": toolkits });
    if let Ok(mut c) = COMPOSIO_CATALOG.lock() {
        *c = Some((std::time::Instant::now(), body.clone()));
    }
    Ok(Json(body))
}

/// Create an auth config on Composio's managed sign-in for a toolkit that has
/// none in this project yet, so any app with managed sign-in connects in one
/// click. Returns the new config's id.
async fn create_managed_auth_config(state: &AppState, slug: &str) -> Option<String> {
    let resp = state
        .http_client
        .post(format!("{}/auth_configs", COMPOSIO_BASE_URL))
        .headers(composio_request_headers(&state.composio_api_key))
        .json(&serde_json::json!({
            "toolkit": { "slug": slug },
            "auth_config": { "type": "use_composio_managed_auth", "name": format!("zWork {slug}") }
        }))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        tracing::warn!("Composio managed auth config for {} failed: {}", slug, resp.status());
        return None;
    }
    let body: Value = resp.json_capped(http_body::SMALL).await.ok()?;
    body.get("auth_config")
        .and_then(|a| a.get("id"))
        .or_else(|| body.get("id"))
        .and_then(|id| id.as_str())
        .map(str::to_string)
}

async fn composio_tools(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, String)> {
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|s| (s, "access_denied".into()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|s| (s, "user_lookup_failed".into()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".into()))?;

    if state.composio_api_key.is_empty() {
        return Ok(Json(serde_json::json!({"tools": [], "connected_apps": []})));
    }

    let url = format!(
        "{}/connected_accounts?user_ids={}",
        COMPOSIO_BASE_URL,
        urlencoding::encode(&user.user_id)
    );
    let resp = state
        .http_client
        .get(&url)
        .headers(composio_request_headers(&state.composio_api_key))
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_unreachable".into()))?;

    let composio_body: Value = resp
        .json_capped(http_body::API)
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_invalid_response".into()))?;

    let items = composio_body
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let connected_apps: Vec<String> = items
        .iter()
        .filter_map(|acc| {
            let status = acc.get("status").and_then(|s| s.as_str()).unwrap_or("");
            if status != "ACTIVE" {
                return None;
            }
            acc.get("toolkit")
                .and_then(|t| t.get("slug"))
                .and_then(|s| s.as_str())
                .or_else(|| acc.get("appUniqueId").and_then(|v| v.as_str()))
                .map(|s| s.to_lowercase())
        })
        .collect();

    let mut all_tools: Vec<Value> = Vec::new();

    for app in &connected_apps {
        let tools_url = format!(
            // Without a limit Composio pages at 20, alphabetically: Gmail stopped at
            // GET_FILTER (no SEND_EMAIL), Notion at DUPLICATE_PAGE (no search).
            // `important` is Composio's curated set, so big toolkits stay small.
            "{}/tools?toolkit_slug={}&toolkit_versions=latest&important=true&limit=200",
            COMPOSIO_BASE_URL,
            urlencoding::encode(app)
        );
        let tools_resp = match state
            .http_client
            .get(&tools_url)
            .headers(composio_request_headers(&state.composio_api_key))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("Composio tools fetch failed for {}: {}", app, e);
                continue;
            }
        };

        if !tools_resp.status().is_success() {
            let status = tools_resp.status();
            let body = tools_resp.error_text().await;
            tracing::warn!(
                "Composio tools non-success for {}: {} {}",
                app,
                status,
                body.chars().take(200).collect::<String>()
            );
            continue;
        }

        let tools_body: Value = match tools_resp.json_capped(http_body::API).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("Composio tools JSON parse failed for {}: {}", app, e);
                continue;
            }
        };

        let tool_items = tools_body
            .get("items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        for t in &tool_items {
            let slug = t
                .get("slug")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let name = t
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or(&slug)
                .to_string();
            let desc = t
                .get("description")
                .and_then(|d| d.as_str())
                .unwrap_or("")
                .to_string();
            // v3 calls the input schema `input_parameters`; there is no `parameters`.
            let params = t.get("input_parameters").or_else(|| t.get("parameters")).cloned().unwrap_or_else(|| {
                serde_json::json!({"type": "object", "properties": {}})
            });
            all_tools.push(serde_json::json!({
                "name": format!("composio__{}", slug),
                "description": if desc.is_empty() { format!("Composio action: {}", name) } else { desc },
                "parameters": params,
            }));
        }
    }

    Ok(Json(serde_json::json!({
        "tools": all_tools,
        "connected_apps": connected_apps,
    })))
}

async fn composio_execute(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let access = ensure_gateway_access(&state, &headers)
        .await
        .map_err(|s| (s, "access_denied".into()))?;
    let user = resolve_app_user(&state, access)
        .await
        .map_err(|s| (s, "user_lookup_failed".into()))?
        .ok_or((StatusCode::UNAUTHORIZED, "not_signed_in".into()))?;

    if state.composio_api_key.is_empty() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "composio_not_configured".into()));
    }

    // Tool slugs are like GMAIL_SEND_EMAIL; anything else could walk the
    // request to another Composio endpoint under our API key.
    if slug.is_empty()
        || !slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err((StatusCode::BAD_REQUEST, "invalid_tool_slug".into()));
    }
    let exec_url = format!("{}/tools/execute/{}", COMPOSIO_BASE_URL, slug);
    let exec_body = serde_json::json!({
        "user_id": user.user_id,
        "arguments": body,
    });

    let resp = state
        .http_client
        .post(&exec_url)
        .headers(composio_request_headers(&state.composio_api_key))
        .json(&exec_body)
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "composio_unreachable".into()))?;

    let resp_status = resp.status();
    let resp_text = resp.text_capped(http_body::LARGE).await;
    if !resp_status.is_success() {
        let text = resp_text.as_deref().unwrap_or_default();
        tracing::warn!("Composio execute {} failed: {}", slug, text.chars().take(200).collect::<String>());
    }
    Ok(Json(composio_execute_reply(resp_status.is_success(), resp_text)))
}

/// The tool result for the agent. A reply that couldn't be read (too large,
/// cut off) is an error, never an empty success.
fn composio_execute_reply(ok: bool, text: Result<String, http_body::BodyError>) -> Value {
    match (ok, text) {
        (true, Ok(text)) => serde_json::json!({
            "isError": false,
            "content": [{"type": "text", "text": text}]
        }),
        (false, Ok(text)) => serde_json::json!({
            "isError": true,
            "content": [{"type": "text", "text": format!("Composio error: {}", text.chars().take(500).collect::<String>())}]
        }),
        (_, Err(e)) => serde_json::json!({
            "isError": true,
            "content": [{"type": "text", "text": format!("Composio error: {e}")}]
        }),
    }
}

/// OAuth callback endpoint that receives the redirect after a user
/// completes the Composio connection flow in their browser.
async fn composio_callback() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Connected &ndash; zWork</title>
<meta name="viewport" content="width=device-width,initial-scale=1">
<style>
  body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
         display: flex; align-items: center; justify-content: center; min-height: 100vh;
         margin: 0; background: #f8f9fa; color: #1a1a2e; }
  .card { background: #fff; border-radius: 16px; padding: 40px 48px; text-align: center;
          box-shadow: 0 4px 24px rgba(0,0,0,.06); max-width: 400px; }
  h1 { font-size: 20px; margin: 0 0 8px; }
  p { font-size: 14px; color: #6b7280; margin: 0 0 24px; line-height: 1.5; }
  .check { display: inline-flex; align-items: center; justify-content: center;
           width: 48px; height: 48px; border-radius: 50%; background: #10b9811a;
           margin-bottom: 16px; }
  .check svg { width: 24px; height: 24px; color: #10b981; }
</style>
</head>
<body>
<div class="card">
  <div class="check">
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"
         stroke-linecap="round" stroke-linejoin="round">
      <polyline points="20 6 9 17 4 12"></polyline>
    </svg>
  </div>
  <h1>App connected</h1>
  <p>Your app has been connected to zWork. You can close this window and return to the app.</p>
</div>
</body>
</html>"#,
    )
}

async fn desktop_auth_start(
    Query(query): Query<DesktopAuthStartQuery>,
) -> Result<Redirect, StatusCode> {
    if query.port == 0 {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut sign_in_url = format!(
        "https://api.tryzwork.app/api/auth/desktop/google?port={}",
        query.port,
    );
    // Round-trip the client's nonce so the localhost callback can be bound to
    // this sign-in attempt (verified by the Tauri host).
    if let Some(nonce) = valid_desktop_nonce(query.nonce.as_deref()) {
        sign_in_url.push_str("&nonce=");
        sign_in_url.push_str(&urlencoding::encode(nonce));
    }

    Ok(Redirect::temporary(&sign_in_url))
}

/// A desktop-auth nonce is only safe to embed in redirect URLs (and inside
/// the OAuth state composite) if it stays alphanumeric/dash/underscore — the
/// Tauri host generates UUIDs.
fn valid_desktop_nonce(nonce: Option<&str>) -> Option<&str> {
    nonce.filter(|n| {
        !n.is_empty()
            && n.len() <= 128
            && n.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

fn localhost_auth_redirect(port: u16, key: &str, value: &str, nonce: Option<&str>) -> Redirect {
    let mut redirect = format!(
        "http://127.0.0.1:{}/callback?{}={}",
        port,
        key,
        urlencoding::encode(value)
    );
    if let Some(nonce) = nonce {
        redirect.push_str("&nonce=");
        redirect.push_str(&urlencoding::encode(nonce));
    }
    Redirect::temporary(&redirect)
}

async fn desktop_google_auth_start(
    State(state): State<AppState>,
    Query(query): Query<DesktopAuthStartQuery>,
) -> Result<Redirect, StatusCode> {
    if query.port == 0 {
        return Err(StatusCode::BAD_REQUEST);
    }

    if state.google_client_id.trim().is_empty() || state.google_client_secret.trim().is_empty() {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }

    let state_value = format!(
        "oauth_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    // Round-trip the desktop client's nonce inside the OAuth state so the
    // callback can hand it back to the localhost listener. The nonce contains
    // no dots (see valid_desktop_nonce), so the composite splits cleanly.
    let state_value = match valid_desktop_nonce(query.nonce.as_deref()) {
        Some(nonce) => format!("{state_value}.{nonce}"),
        None => state_value,
    };
    let expires_at = Utc::now() + Duration::minutes(10);

    sqlx::query(
        r#"
        INSERT INTO desktop_oauth_states (state, port, expires_at)
        VALUES ($1, $2, $3)
        "#,
    )
    .bind(&state_value)
    .bind(i32::from(query.port))
    .bind(expires_at)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let params = [
        ("client_id", state.google_client_id.as_str()),
        (
            "redirect_uri",
            "https://api.tryzwork.app/api/auth/callback/google",
        ),
        ("response_type", "code"),
        ("scope", "openid email profile"),
        ("access_type", "offline"),
        ("prompt", "select_account"),
        ("state", state_value.as_str()),
    ];

    let oauth_url =
        reqwest::Url::parse_with_params("https://accounts.google.com/o/oauth2/v2/auth", params)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Redirect::temporary(oauth_url.as_ref()))
}

/// Forward a Google OAuth callback to Better Auth for the web sign-in flow.
///
/// The Google OAuth app has a single redirect URI routed to Axum. When the
/// callback's `state` isn't one we issued for the desktop flow, it's a web
/// (Better Auth) flow — so we act as a dispatcher: replay the request to
/// `better_auth:3000/api/auth/callback/google`, forwarding the browser's Cookie
/// header (which carries Better Auth's PKCE state cookie), then relay Better
/// Auth's response verbatim (status, all headers incl. `Set-Cookie` + the 302
/// `Location`, and body) back to the browser.
async fn forward_callback_to_better_auth(
    state: &AppState,
    headers: &HeaderMap,
    query: &GoogleCallbackQuery,
) -> Result<Response, StatusCode> {
    let mut forward_url = state
        .auth_internal_base
        .join("callback/google")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    {
        let mut q = forward_url.query_pairs_mut();
        if let Some(code) = query.code.as_deref() {
            q.append_pair("code", code);
        }
        if let Some(state_value) = query.state.as_deref() {
            q.append_pair("state", state_value);
        }
        if let Some(error) = query.error.as_deref() {
            q.append_pair("error", error);
        }
        if let Some(error_description) = query.error_description.as_deref() {
            q.append_pair("error_description", error_description);
        }
    }

    let mut req = state.auth_forward_client.get(forward_url.as_str());
    // The state cookie is what lets Better Auth correlate this callback with
    // the sign-in request it minted — it MUST travel with the forward.
    let cookie_present = headers.get(header::COOKIE).is_some();
    let cookie_preview = headers
        .get(header::COOKIE)
        .and_then(|c| c.to_str().ok())
        .map(|s| {
            // Log only cookie names, not values (values may be sensitive).
            s.split(';')
                .filter_map(|kv| kv.trim().split('=').next())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    tracing::info!(
        "demo-auth-debug: callback forward state={} cookie_present={} cookie_names=[{}] all_headers=[{}]",
        query.state.as_deref().unwrap_or(""),
        cookie_present,
        cookie_preview,
        headers.keys().map(|k| k.as_str()).collect::<Vec<_>>().join(",")
    );
    if let Some(cookie) = headers.get(header::COOKIE) {
        req = req.header(header::COOKIE, cookie.clone());
    }
    if let Some(ua) = headers.get(header::USER_AGENT) {
        req = req.header(header::USER_AGENT, ua.clone());
    }

    let upstream = req
        .send()
        .await
        .map_err(|e| {
            tracing::warn!("better_auth callback forward failed: {e}");
            StatusCode::BAD_GATEWAY
        })?;

    let status = upstream.status();
    let upstream_headers = upstream.headers().clone();
    let body = axum::body::Body::from_stream(upstream.bytes_stream());
    let mut response = Response::new(body);
    *response.status_mut() = status;
    // Relay every hop-by-hop-safe header — critically Set-Cookie and Location.
    for (name, value) in upstream_headers.iter() {
        // Skip headers that the HTTP transport owns; copying them confuses clients.
        if matches!(
            name.as_str(),
            "content-length" | "transfer-encoding" | "connection" | "content-encoding"
        ) {
            continue;
        }
        response.headers_mut().append(name.clone(), value.clone());
    }
    Ok(response)
}

async fn desktop_google_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<GoogleCallbackQuery>,
) -> Result<Response, StatusCode> {
    let state_value = query.state.as_deref().ok_or(StatusCode::BAD_REQUEST)?;
    let oauth_state = sqlx::query_as::<_, DesktopOauthState>(
        r#"
        DELETE FROM desktop_oauth_states
        WHERE state = $1
          AND expires_at > NOW()
        RETURNING state, port, expires_at
        "#,
    )
    .bind(state_value)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // Desktop flow: state matched a row we issued → run the desktop token
    // exchange + localhost:{port} redirect (unchanged path below).
    let Some(oauth_state) = oauth_state else {
        // Web flow: this state was minted by Better Auth, not us. Google Console
        // has a single redirect URI routed to Axum, so we act as a dispatcher —
        // forward the original request (query + Cookie header carrying Better
        // Auth's PKCE state cookie) to better_auth:3000 and relay its response
        // verbatim. Better Auth validates the state cookie, exchanges the code,
        // sets its session cookie, and 302s to the caller's callbackURL.
        return forward_callback_to_better_auth(&state, &headers, &query).await;
    };

    let port = u16::try_from(oauth_state.port).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    // The client nonce rode inside the OAuth state (see
    // desktop_google_auth_start); echo it back on the localhost redirect so
    // the Tauri host can bind this callback to its sign-in attempt.
    let nonce = state_value.split_once('.').map(|(_, n)| n);

    if let Some(error) = query.error.as_deref() {
        let detail = query
            .error_description
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(error);
        return Ok(localhost_auth_redirect(port, "error", detail, nonce).into_response());
    }

    let code = query.code.as_deref().ok_or(StatusCode::BAD_REQUEST)?;
    let token_response = state
        .http_client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code),
            ("client_id", state.google_client_id.as_str()),
            ("client_secret", state.google_client_secret.as_str()),
            (
                "redirect_uri",
                "https://api.tryzwork.app/api/auth/callback/google",
            ),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;

    if !token_response.status().is_success() {
        return Ok(localhost_auth_redirect(
            port,
            "error",
            "google_token_exchange_failed",
            nonce,
        )
        .into_response());
    }

    let token_payload = token_response
        .json_capped::<GoogleTokenResponse>(http_body::SMALL)
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;

    let userinfo_response = state
        .http_client
        .get("https://openidconnect.googleapis.com/v1/userinfo")
        .bearer_auth(&token_payload.access_token)
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;

    if !userinfo_response.status().is_success() {
        return Ok(localhost_auth_redirect(
            port,
            "error",
            "google_userinfo_failed",
            nonce,
        )
        .into_response());
    }

    let google_user = userinfo_response
        .json_capped::<GoogleUserInfo>(http_body::SMALL)
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;

    let auth_user = BetterAuthUser {
        id: google_user.sub,
        email: Some(google_user.email),
        name: google_user.name,
        email_verified: google_user.email_verified,
    };
    let app_user = match upsert_app_user(&state, &auth_user).await {
        Ok(user) => user,
        Err(StatusCode::FORBIDDEN) => {
            return Ok(localhost_auth_redirect(port, "error", "google_email_not_verified", nonce).into_response());
        }
        Err(status) => return Err(status),
    };
    let desktop_code = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let expires_at = Utc::now() + Duration::minutes(5);

    sqlx::query(
        r#"
        INSERT INTO desktop_auth_codes (code, user_id, email, name, expires_at)
        VALUES ($1, $2, $3, $4, $5)
        "#,
    )
    .bind(&desktop_code)
    .bind(&app_user.user_id)
    .bind(&app_user.email)
    .bind(&app_user.name)
    .bind(expires_at)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(localhost_auth_redirect(port, "code", &desktop_code, nonce).into_response())
}

async fn desktop_auth_exchange(
    State(state): State<AppState>,
    Json(body): Json<DesktopAuthExchangeRequest>,
) -> Result<Json<DesktopAuthExchangeResponse>, StatusCode> {
    let code = body.code.trim();
    if code.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let claimed = sqlx::query_as::<_, (String, String, String)>(
        r#"
        UPDATE desktop_auth_codes
        SET used_at = NOW()
        WHERE code = $1
          AND used_at IS NULL
          AND expires_at > NOW()
        RETURNING user_id, email, name
        "#,
    )
    .bind(code)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::UNAUTHORIZED)?;

    // Same matching as every other sign-in, so a desktop sign-in lands on the
    // person's one row.
    let (user_id, email, name) = claimed;
    let app_user = upsert_app_user(
        &state,
        // The Google callback already matched this id to its row.
        &BetterAuthUser { id: user_id, email: Some(email), name: Some(name), email_verified: None },
    )
    .await?;

    Ok(Json(mint_desktop_access_token(&state, &app_user).await?))
}

async fn desktop_auth_logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let token = read_bearer_token(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let result = sqlx::query("DELETE FROM desktop_access_tokens WHERE token = $1")
        .bind(token)
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if result.rows_affected() == 0 {
        return Err(StatusCode::UNAUTHORIZED);
    }

    Ok(StatusCode::NO_CONTENT)
}

async fn desktop_email_sign_in(
    State(state): State<AppState>,
    Json(body): Json<DesktopEmailSignInRequest>,
) -> Result<Json<DesktopAuthExchangeResponse>, (StatusCode, String)> {
    if !state.features.email_auth {
        return Err((StatusCode::NOT_FOUND, "email_auth_disabled".to_string()));
    }

    let email = body.email.trim();
    let password = body.password.trim();

    if email.is_empty() || password.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "email_and_password_required".to_string(),
        ));
    }

    let auth_user = better_auth_sign_in_email(&state, email, password).await?;
    let app_user = upsert_app_user(&state, &auth_user)
        .await
        .map_err(|status| (status, "app_user_upsert_failed".to_string()))?;
    let response = mint_desktop_access_token(&state, &app_user)
        .await
        .map_err(|status| (status, "desktop_token_create_failed".to_string()))?;
    Ok(Json(response))
}

async fn desktop_email_sign_up(
    State(state): State<AppState>,
    Json(body): Json<DesktopEmailSignUpRequest>,
) -> Result<Json<DesktopEmailSignUpResponse>, (StatusCode, String)> {
    if !state.features.email_auth {
        return Err((StatusCode::NOT_FOUND, "email_auth_disabled".to_string()));
    }

    let name = body.name.trim();
    let email = body.email.trim();
    let password = body.password.trim();

    if name.is_empty() || email.is_empty() || password.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "name_email_password_required".to_string(),
        ));
    }

    better_auth_sign_up_email(&state, name, email, password, body.callback_url.as_deref()).await?;

    Ok(Json(DesktopEmailSignUpResponse {
        ok: true,
        verification_required: true,
        message: "Check your email to verify your account before signing in.".to_string(),
    }))
}

async fn analytics_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AnalyticsSummary>, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let root_requests_today: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM gateway_requests
        WHERE user_id = $1
          AND request_kind = 'root'
          AND created_at >= date_trunc('day', NOW())
        "#,
    )
    .bind(&user.user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let continuation_requests_today: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM gateway_requests
        WHERE user_id = $1
          AND request_kind = 'continuation'
          AND created_at >= date_trunc('day', NOW())
        "#,
    )
    .bind(&user.user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let active_runs: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(DISTINCT run_id)
        FROM gateway_requests
        WHERE user_id = $1
          AND request_kind = 'root'
          AND finished_at IS NULL
          AND created_at >= NOW() - INTERVAL '30 minutes'
        "#,
    )
    .bind(&user.user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let root_requests_total: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM gateway_requests
        WHERE user_id = $1
          AND request_kind = 'root'
        "#,
    )
    .bind(&user.user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let continuation_requests_total: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM gateway_requests
        WHERE user_id = $1
          AND request_kind = 'continuation'
        "#,
    )
    .bind(&user.user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // Usage bars count spend in units (one ≈ a typical Flash message), so a
    // costlier model fills them faster in proportion to what it costs.
    let limits = resolve_usage_limits(&state, &user.tier).await;
    let five_hour_used = usd_to_units(&state, spent_usd(&state, &user.user_id, &user.tier, 5).await?);
    let weekly_used = usd_to_units(&state, spent_usd(&state, &user.user_id, &user.tier, 24 * 7).await?);
    let five_hour_limit = usd_to_units(&state, limits.five_hour_usd).max(1);
    let weekly_limit = usd_to_units(&state, limits.weekly_usd).max(1);
    // New tasks are refused while either window is spent; say when both are clear.
    let refills_at = back_under_at(&state, &user.user_id, &user.tier, 5, limits.five_hour_usd)
        .await
        .max(back_under_at(&state, &user.user_id, &user.tier, 24 * 7, limits.weekly_usd).await)
        .map(|t| t.to_rfc3339());
    let free_escalations_left = if plan_rank(&user.tier) == 0 {
        Some((state.gateway.free_escalations_30d - free_escalations_used(&state, &user.user_id).await?).max(0))
    } else {
        None
    };

    let rows = sqlx::query_as::<_, AnalyticsDayRow>(
        r#"
        SELECT
            DATE(created_at) AS day,
            COUNT(*) FILTER (WHERE request_kind = 'root')::BIGINT AS roots,
            COUNT(*) FILTER (WHERE request_kind = 'continuation')::BIGINT AS continuations
        FROM gateway_requests
        WHERE user_id = $1
          AND created_at >= NOW() - INTERVAL '7 days'
        GROUP BY DATE(created_at)
        ORDER BY day ASC
        "#,
    )
    .bind(&user.user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let past_week = rows
        .into_iter()
        .map(|row| AnalyticsDay {
            day: row.day.to_string(),
            roots: row.roots,
            continuations: row.continuations,
        })
        .collect();

    let month_rows = sqlx::query_as::<_, AnalyticsDayRow>(
        r#"
        SELECT
            DATE(created_at) AS day,
            COUNT(*) FILTER (WHERE request_kind = 'root')::BIGINT AS roots,
            COUNT(*) FILTER (WHERE request_kind = 'continuation')::BIGINT AS continuations
        FROM gateway_requests
        WHERE user_id = $1
          AND created_at >= NOW() - INTERVAL '30 days'
        GROUP BY DATE(created_at)
        ORDER BY day ASC
        "#,
    )
    .bind(&user.user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let past_month = month_rows
        .into_iter()
        .map(|row| AnalyticsDay {
            day: row.day.to_string(),
            roots: row.roots,
            continuations: row.continuations,
        })
        .collect();

    // A year of daily activity for the Analytics heatmap (53 full weeks).
    let year_rows = sqlx::query_as::<_, AnalyticsDayRow>(
        r#"
        SELECT
            DATE(created_at) AS day,
            COUNT(*) FILTER (WHERE request_kind = 'root')::BIGINT AS roots,
            COUNT(*) FILTER (WHERE request_kind = 'continuation')::BIGINT AS continuations
        FROM gateway_requests
        WHERE user_id = $1
          AND created_at >= NOW() - INTERVAL '371 days'
        GROUP BY DATE(created_at)
        ORDER BY day ASC
        "#,
    )
    .bind(&user.user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let past_year = year_rows
        .into_iter()
        .map(|row| AnalyticsDay {
            day: row.day.to_string(),
            roots: row.roots,
            continuations: row.continuations,
        })
        .collect();

    let managed_gateway_ready =
        state.features.hosted_gateway && !state.gateway.providers.is_empty();
    let managed_gateway_status = if managed_gateway_ready {
        let provider_list = state
            .gateway
            .providers
            .iter()
            .map(|provider| {
                if provider.fallback_model.trim().is_empty()
                    || provider.fallback_model.trim() == provider.primary_model.trim()
                {
                    format!("{} ({})", provider.name, provider.primary_model)
                } else {
                    format!(
                        "{} ({}, fallback {})",
                        provider.name, provider.primary_model, provider.fallback_model
                    )
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        format!(
            "{} is ready via {}",
            state.gateway.router_label, provider_list
        )
    } else if !state.features.hosted_gateway {
        "Hosted gateway is disabled on this server.".to_string()
    } else {
        "Hosted gateway is not configured yet. Add at least one provider API key on the server."
            .to_string()
    };

    let billing_enabled = state.features.billing && stripe_billing_ready(&state);
    let billing_status = if billing_enabled {
        "Stripe billing is configured.".to_string()
    } else if !state.features.billing {
        "Stripe billing is disabled on this server.".to_string()
    } else {
        "Stripe billing is not configured yet. Set the Stripe secret and Pro price IDs on the server.".to_string()
    };

    let mut owner_provider_overview = Vec::new();

    if is_owner_email(&state, &user.email) {
        let aggregate_rows = sqlx::query_as::<_, ProviderAggregateRow>(
            r#"
            SELECT
                COALESCE(provider_name, 'Unknown') AS provider_name,
                COUNT(*)::BIGINT AS requests_7d,
                COUNT(*) FILTER (WHERE request_kind = 'root')::BIGINT AS roots_7d,
                COUNT(*) FILTER (WHERE request_kind = 'continuation')::BIGINT AS continuations_7d,
                COALESCE(SUM(total_tokens), 0)::BIGINT AS total_tokens_7d,
                COALESCE(SUM(prompt_tokens), 0)::BIGINT AS prompt_tokens_7d,
                COALESCE(SUM(completion_tokens), 0)::BIGINT AS completion_tokens_7d
            FROM gateway_requests
            WHERE created_at >= NOW() - INTERVAL '7 days'
            GROUP BY COALESCE(provider_name, 'Unknown')
            ORDER BY requests_7d DESC, provider_name ASC
            "#,
        )
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

        let snapshot_rows = sqlx::query_as::<_, ProviderSnapshotRow>(
            r#"
            SELECT
                provider_name,
                last_model_id,
                last_status,
                requests_limit_day,
                requests_remaining_day,
                requests_reset_day_seconds,
                tokens_limit_minute,
                tokens_remaining_minute,
                tokens_reset_minute_seconds,
                observed_at
            FROM provider_snapshots
            "#,
        )
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

        for aggregate in aggregate_rows {
            if aggregate.provider_name == "Unknown" {
                continue;
            }
            let snapshot = snapshot_rows
                .iter()
                .find(|row| row.provider_name == aggregate.provider_name);
            owner_provider_overview.push(ProviderOverview {
                provider_name: aggregate.provider_name,
                requests_7d: aggregate.requests_7d,
                roots_7d: aggregate.roots_7d,
                continuations_7d: aggregate.continuations_7d,
                total_tokens_7d: aggregate.total_tokens_7d,
                prompt_tokens_7d: aggregate.prompt_tokens_7d,
                completion_tokens_7d: aggregate.completion_tokens_7d,
                last_model_id: snapshot.and_then(|row| row.last_model_id.clone()),
                last_status: snapshot.and_then(|row| row.last_status),
                last_observed_at: snapshot.map(|row| row.observed_at.to_rfc3339()),
                requests_limit_day: snapshot.and_then(|row| row.requests_limit_day),
                requests_remaining_day: snapshot.and_then(|row| row.requests_remaining_day),
                requests_reset_day_seconds: snapshot.and_then(|row| row.requests_reset_day_seconds),
                tokens_limit_minute: snapshot.and_then(|row| row.tokens_limit_minute),
                tokens_remaining_minute: snapshot.and_then(|row| row.tokens_remaining_minute),
                tokens_reset_minute_seconds: snapshot
                    .and_then(|row| row.tokens_reset_minute_seconds),
            });
        }
    }

    Ok(Json(AnalyticsSummary {
        user,
        router_label: state.gateway.router_label.clone(),
        root_requests_today,
        continuation_requests_today,
        active_runs,
        root_requests_total,
        continuation_requests_total,
        five_hour_limit,
        five_hour_used,
        weekly_limit,
        weekly_used,
        refills_at,
        free_escalations_left,
        free_escalations_limit: state.gateway.free_escalations_30d,
        past_week,
        past_month,
        past_year,
        managed_gateway_ready,
        managed_gateway_status,
        billing_enabled,
        billing_status,
        owner_provider_overview,
        api_url: "https://api.tryzwork.app/health".to_string(),
        analytics_url: "https://us.posthog.com/project/397748".to_string(),
        db_url: "https://db.tryzwork.app/".to_string(),
    }))
}

// -- Web chat handlers --

async fn web_chats_list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let chats = sqlx::query_as::<_, WebChat>(
        r#"
        SELECT id, user_id, title, created_at, updated_at
        FROM web_chats
        WHERE user_id = $1
        ORDER BY updated_at DESC
        "#,
    )
    .bind(&user.user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({ "chats": chats })))
}

async fn web_chats_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateWebChatPayload>,
) -> Result<Json<WebChat>, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let title = body
        .title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "New chat".to_string());

    let chat = sqlx::query_as::<_, WebChat>(
        r#"
        INSERT INTO web_chats (user_id, title)
        VALUES ($1, $2)
        RETURNING id, user_id, title, created_at, updated_at
        "#,
    )
    .bind(&user.user_id)
    .bind(&title)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(chat))
}

async fn web_chats_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
) -> Result<Json<Value>, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let chat = sqlx::query_as::<_, WebChat>(
        r#"
        SELECT id, user_id, title, created_at, updated_at
        FROM web_chats
        WHERE id = $1
        "#,
    )
    .bind(chat_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    if chat.user_id != user.user_id {
        return Err(StatusCode::FORBIDDEN);
    }

    let messages = sqlx::query_as::<_, WebChatMessage>(
        r#"
        SELECT id, chat_id, role, content, created_at
        FROM web_chat_messages
        WHERE chat_id = $1
        ORDER BY created_at ASC
        "#,
    )
    .bind(chat_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({
        "id": chat.id,
        "user_id": chat.user_id,
        "title": chat.title,
        "created_at": chat.created_at,
        "updated_at": chat.updated_at,
        "messages": messages,
    })))
}

async fn web_chats_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
    Json(body): Json<UpdateWebChatPayload>,
) -> Result<Json<WebChat>, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let existing = sqlx::query_scalar::<_, String>(
        r#"SELECT user_id FROM web_chats WHERE id = $1"#,
    )
    .bind(chat_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    if existing != user.user_id {
        return Err(StatusCode::FORBIDDEN);
    }

    let title = body.title.trim();
    if title.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let chat = sqlx::query_as::<_, WebChat>(
        r#"
        UPDATE web_chats
        SET title = $2, updated_at = NOW()
        WHERE id = $1
        RETURNING id, user_id, title, created_at, updated_at
        "#,
    )
    .bind(chat_id)
    .bind(title)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(chat))
}

async fn web_chats_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let existing = sqlx::query_scalar::<_, String>(
        r#"SELECT user_id FROM web_chats WHERE id = $1"#,
    )
    .bind(chat_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    if existing != user.user_id {
        return Err(StatusCode::FORBIDDEN);
    }

    sqlx::query(r#"DELETE FROM web_chats WHERE id = $1"#)
        .bind(chat_id)
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(StatusCode::NO_CONTENT)
}

async fn web_chats_add_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
    Json(body): Json<AddWebChatMessagePayload>,
) -> Result<Json<WebChatMessage>, StatusCode> {
    let access = ensure_gateway_access(&state, &headers).await?;
    let user = resolve_app_user(&state, access)
        .await?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let existing = sqlx::query_scalar::<_, String>(
        r#"SELECT user_id FROM web_chats WHERE id = $1"#,
    )
    .bind(chat_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    if existing != user.user_id {
        return Err(StatusCode::FORBIDDEN);
    }

    let valid_roles = ["user", "assistant", "system"];
    if !valid_roles.contains(&body.role.as_str()) {
        return Err(StatusCode::BAD_REQUEST);
    }

    let message = sqlx::query_as::<_, WebChatMessage>(
        r#"
        INSERT INTO web_chat_messages (chat_id, role, content)
        VALUES ($1, $2, $3)
        RETURNING id, chat_id, role, content, created_at
        "#,
    )
    .bind(chat_id)
    .bind(&body.role)
    .bind(&body.content)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // Bump the chat's updated_at so it surfaces at the top of the list
    let _ = sqlx::query(r#"UPDATE web_chats SET updated_at = NOW() WHERE id = $1"#)
        .bind(chat_id)
        .execute(&state.db)
        .await;

    Ok(Json(message))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let _ = admin_insights::STARTED_AT.set(Utc::now());

    let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("Failed to connect to Postgres");

    bootstrap_schema(&pool)
        .await
        .expect("Failed to bootstrap Postgres schema");

    let auth_internal_base = load_auth_internal_base();
    let auth_session_url = load_auth_session_url(&auth_internal_base);

    let state = AppState {
        posthog_client: Client::new(),
        posthog_key: std::env::var("POSTHOG_API_KEY").unwrap_or_default(),
        posthog_host: std::env::var("POSTHOG_HOST")
            .unwrap_or_else(|_| "https://app.posthog.com".to_string()),
        stripe_secret_key: std::env::var("STRIPE_SECRET_KEY").unwrap_or_default(),
        stripe_webhook_secret: std::env::var("STRIPE_WEBHOOK_SECRET").unwrap_or_default(),
        db: pool,
        http_client: Client::new(),
        auth_forward_client: Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("failed to build auth forward client"),
        auth_session_url,
        auth_internal_base,
        auth_public_base: std::env::var("AUTH_PUBLIC_BASE")
            .unwrap_or_else(|_| "https://api.tryzwork.app/api/auth".to_string()),
        google_client_id: std::env::var("GOOGLE_CLIENT_ID").unwrap_or_default(),
        google_client_secret: std::env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default(),
        owner_emails: std::env::var("OWNER_EMAILS")
            .unwrap_or_default()
            .split(',')
            .map(|item| item.trim().to_ascii_lowercase())
            .filter(|item| !item.is_empty())
            .collect(),
        features: AppFeatures {
            hosted_gateway: env_bool("ENABLE_HOSTED_GATEWAY", false),
            billing: env_bool("ENABLE_BILLING", false),
            email_auth: env_bool("ENABLE_EMAIL_AUTH", false),
            coupons: env_bool("ENABLE_COUPONS", false),
        },
        gateway: GatewayConfig {
            router_label: env_or("ROUTER_LABEL", "zWork Router"),
            providers: load_gateway_providers(),
            bearer_token: std::env::var("ZWORK_GATEWAY_TOKEN").unwrap_or_default(),
            max_concurrent_roots: std::env::var("MAX_CONCURRENT_ROOT_RUNS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(3),
            pro_max_concurrent_roots: std::env::var("PRO_MAX_CONCURRENT_ROOT_RUNS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(10),
            max_max_concurrent_roots: std::env::var("MAX_MAX_CONCURRENT_ROOT_RUNS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(20),
            pro_weekly_usd: env_f64("PRO_WEEKLY_USD", 1.50),
            max_weekly_usd: env_f64("MAX_WEEKLY_USD", 6.00),
            free_pool_weekly_usd: env_f64("FREE_POOL_WEEKLY_USD", 15.0),
            free_user_weekly_min_usd: env_f64("FREE_USER_WEEKLY_MIN_USD", 0.05),
            free_user_weekly_max_usd: env_f64("FREE_USER_WEEKLY_MAX_USD", 0.25),
            five_hour_share: env_f64("FIVE_HOUR_SHARE", 0.25),
            free_escalations_30d: std::env::var("FREE_ESCALATIONS_30D")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(3),
            router_ab_percent: std::env::var("ROUTER_AB_PERCENT")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0)
                .min(100),
            escalate_after_calls: std::env::var("ROUTER_ESCALATE_AFTER_CALLS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(60),
            escalated_handback_calls: std::env::var("ROUTER_ESCALATED_HANDBACK_CALLS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(6),
            vision_for_images: std::env::var("ROUTER_VISION_FOR_IMAGES")
                .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes")),
            free_models: !std::env::var("ROUTER_FREE_MODELS")
                .is_ok_and(|v| matches!(v.trim(), "0" | "false" | "no")),
            free_per_user_daily: std::env::var("ROUTER_FREE_PER_USER_DAILY")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(100),
            free_model_list: free_model_list(std::env::var("ROUTER_FREE_MODEL_LIST").ok().as_deref()),
            nvidia_api_key: std::env::var("NVIDIA_API_KEY").unwrap_or_default().trim().to_string(),
            nvidia_base_url: std::env::var("NVIDIA_BASE_URL")
                .ok()
                .map(|v| v.trim().trim_end_matches('/').to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "https://integrate.api.nvidia.com/v1".to_string()),
            continuation_headroom: env_f64("CONTINUATION_HEADROOM", 1.5),
            usage_unit_usd: env_f64("USAGE_UNIT_USD", 0.008),
            dev_coupon_codes: std::env::var("DEV_COUPON_CODES")
                .unwrap_or_default()
                .split(',')
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect(),
        },
        composio_api_key: std::env::var("COMPOSIO_API_KEY").unwrap_or_default(),
        admin_token_secret: std::env::var("ADMIN_TOKEN_SECRET").unwrap_or_default(),
        admin_token_ttl_hours: std::env::var("ADMIN_TOKEN_TTL_HOURS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(12),
        demo: DemoConfig {
            enabled: env_bool("DEMO_ENABLED", true),
            daily_requests_per_ip: std::env::var("DEMO_DAILY_REQUESTS_PER_IP")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(50),
            daily_counts: Arc::new(DailyCounter::default()),
            max_messages: 20,
            max_total_chars: 32_000,
            max_tokens: std::env::var("DEMO_MAX_TOKENS")
                .ok()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(8192),
            system_prompt: env_or(
                "DEMO_SYSTEM_PROMPT",
                "You are zWork, an action-oriented AI work assistant created by Zemu Liu. \
                 This is a public web demo, so keep answers concise, friendly, and self-contained. \
                 Respond in the same language the user writes in. \
                 You cannot access files, run code, browse the web, or use tools in this demo — \
                 if asked, mention the zWork desktop app for the full experience.",
            ),
        },
    };

    let cors = CorsLayer::new()
        .allow_credentials(true)
        .allow_origin(cors_allowed_origins())
        .allow_methods([
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::PUT,
            axum::http::Method::DELETE,
            axum::http::Method::PATCH,
            axum::http::Method::OPTIONS,
        ])
        .allow_headers([
            header::ACCEPT,
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-api-key"),
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("x-zwork-run-id"),
            HeaderName::from_static("x-zwork-request-kind"),
            HeaderName::from_static("x-zwork-chat-id"),
            HeaderName::from_static("x-zwork-project-id"),
            HeaderName::from_static("x-zwork-app-version"),
            HeaderName::from_static("x-zwork-os"),
        ])
        // The web app (app.tryzwork.app) reads these off its chat replies.
        .expose_headers([
            HeaderName::from_static("x-zwork-router-provider"),
            HeaderName::from_static("x-zwork-router-model"),
        ]);

    // Per-IP rate limit applied only to the credential-handling auth endpoints.
    // 1 token/sec replenish with a burst of 5 covers normal interactive use
    // (typo + retry, going through the OAuth flow) and shuts down the pace
    // needed for credential stuffing or signup spam. ProxyAwareIp keys off
    // the real client IP behind Caddy, and trusts X-Forwarded-For only when
    // the request came through Caddy (see client_ip.rs).
    let auth_governor_conf = Arc::new(
        GovernorConfigBuilder::default()
            .per_second(1)
            .burst_size(5)
            .key_extractor(client_ip::ProxyAwareIp)
            .finish()
            .expect("valid governor config"),
    );
    // Periodically reclaim memory held by the limiter for IPs we haven't
    // seen recently — without this the map grows unbounded.
    let auth_governor_limiter = auth_governor_conf.limiter().clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            auth_governor_limiter.retain_recent();
        }
    });

    let auth_routes = Router::new()
        .route(
            "/api/desktop/auth/email/sign-in",
            post(desktop_email_sign_in),
        )
        .route(
            "/api/desktop/auth/email/sign-up",
            post(desktop_email_sign_up),
        )
        .route("/api/desktop/auth/exchange", post(desktop_auth_exchange))
        // Admin password verification is credential-handling and must be
        // throttled to stop brute-force against ADMIN_PASSWORD.
        .route("/api/admin/verify-password", post(admin_verify_password))
        // Team codes are guessable only by brute force; keep it slow.
        .route("/api/team/redeem", post(team_redeem))
        .layer(GovernorLayer {
            config: auth_governor_conf,
        });

    // Per-IP rate limit for the public demo endpoint. Tighter than auth's
    // 1/s burst-5: a free chat demo invites scripted abuse, so we cap bursts
    // hard. The daily cap (DemoConfig) is the main defense; this stops a
    // single IP from fanning out many concurrent streams within one second.
    let demo_governor_conf = Arc::new(
        GovernorConfigBuilder::default()
            .per_second(1)
            .burst_size(3)
            .key_extractor(client_ip::ProxyAwareIp)
            .finish()
            .expect("valid demo governor config"),
    );
    let demo_governor_limiter = demo_governor_conf.limiter().clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            demo_governor_limiter.retain_recent();
        }
    });
    let demo_routes = Router::new()
        .route("/api/demo/chat", post(demo_chat))
        .layer(GovernorLayer {
            config: demo_governor_conf,
        });

    // "Send logs" from the desktop app needs no sign-in, so cap it per IP:
    // one report every 20 seconds, 3 at once.
    let log_governor_conf = Arc::new(
        GovernorConfigBuilder::default()
            .per_second(20)
            .burst_size(3)
            .key_extractor(client_ip::ProxyAwareIp)
            .finish()
            .expect("valid log report governor config"),
    );
    let log_governor_limiter = log_governor_conf.limiter().clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            log_governor_limiter.retain_recent();
        }
    });
    let log_report_routes = Router::new()
        .route("/api/logs/report", post(log_reports::submit))
        .layer(GovernorLayer {
            config: log_governor_conf,
        });

    // Error reports the app sends on its own: no sign-in, so cap them per IP
    // too (one every 6 seconds, 5 at once) on top of the per-install cap.
    let error_governor_conf = Arc::new(
        GovernorConfigBuilder::default()
            .per_second(6)
            .burst_size(5)
            .key_extractor(client_ip::ProxyAwareIp)
            .finish()
            .expect("valid error report governor config"),
    );
    let error_governor_limiter = error_governor_conf.limiter().clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            error_governor_limiter.retain_recent();
        }
    });
    let error_report_routes = Router::new()
        .route("/api/errors/report", post(error_reports::submit))
        .layer(GovernorLayer {
            config: error_governor_conf,
        });

    // Snapshot GitHub release downloads hourly so the admin downloads chart
    // has a daily series even on days nobody opens the dashboard.
    let snapshot_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            admin_insights::refresh_downloads(&snapshot_state, true).await;
        }
    });

    let app = Router::new()
        .route("/health", get(health_check))
        // The web app (app.tryzwork.app) polls /api/health for backend
        // readiness. Caddy routes /api/* here, so expose health at that path
        // too — otherwise the web client sees a 404 and logs noise.
        .route("/api/health", get(health_check))
        .route("/api/session", get(session_me))
        .route("/api/telemetry/event", post(ingest_telemetry))
        .route("/api/chat/stream", post(ai_proxy))
        .route("/api/chat/completions", post(ai_proxy))
        .route("/api/v1/chat/completions", post(ai_proxy))
        .route("/api/v1/messages", post(ai_proxy_anthropic))
        .route("/api/images/generate", post(image_generate))
        .route("/api/webhooks/stripe", post(stripe_webhook))
        .route("/api/billing/checkout", post(billing_checkout))
        .route("/api/billing/portal", post(billing_portal))
        .route("/api/dev/redeem-coupon", post(redeem_coupon))
        .route("/api/team/accept", post(team_accept))
        .route("/api/desktop/auth/start", get(desktop_auth_start))
        .route("/api/auth/desktop/google", get(desktop_google_auth_start))
        .route("/api/auth/callback/google", get(desktop_google_callback))
        .route("/api/desktop/auth/logout", post(desktop_auth_logout))
        .route("/api/account/delete", post(account::delete))
        .route("/api/analytics/summary", get(analytics_summary))
        .route("/api/users/:google_id", get(get_user_by_google_id))
        .route("/api/users", post(upsert_user))
        .route("/api/users/:google_id/tier", put(update_user_tier))
        // Admin Dashboard Routes
        // (/api/admin/verify-password is defined in auth_routes so it is
        // covered by the per-IP rate limiter.)
        .route("/api/admin/logout", post(admin_logout))
        .route("/api/admin/metrics/overview", get(admin_metrics_overview))
        .route("/api/admin/metrics/health", get(admin_metrics_health))
        .route("/api/admin/metrics/providers", get(admin_metrics_providers))
        .route("/api/admin/metrics/revenue", get(admin_metrics_revenue))
        .route("/api/admin/metrics/engagement", get(admin_metrics_engagement))
        .route("/api/admin/metrics/live", get(admin_metrics_live))
        .route("/api/admin/metrics/finance", get(admin_insights::admin_metrics_finance))
        .route("/api/admin/metrics/downloads", get(admin_insights::admin_metrics_downloads))
        .route("/api/admin/metrics/funnel", get(admin_insights::admin_metrics_funnel))
        .route("/api/admin/metrics/status", get(admin_insights::admin_metrics_status))
        .route("/api/admin/metrics/jobs", get(admin_insights::admin_metrics_jobs))
        .route("/api/admin/users/:user_id/activity", get(admin_insights::admin_user_activity))
        .route("/api/admin/users", get(admin_list_users))
        .route("/api/admin/usage/by-time", get(admin_usage_by_time))
        .route("/api/admin/usage/by-model", get(admin_usage_by_model))
        .route(
            "/api/admin/users/:user_id/tier",
            put(admin_update_user_tier),
        )
        .route(
            "/api/admin/users/:user_id/free-months",
            post(admin_grant_free_months).delete(admin_end_free_months),
        )
        .route("/api/admin/audit", get(admin_audit_list))
        .route("/api/admin/team-codes", post(admin_create_team_code))
        .route("/api/admin/users/:user_id/team-access", delete(admin_revoke_team_access))
        .route("/api/admin/log-reports/:code", get(log_reports::admin_get))
        .route("/api/admin/reports", get(log_reports::admin_list))
        .route("/api/admin/errors", get(error_reports::admin_list))
        // Composio proxy
        .route("/api/composio/status", get(composio_status))
        .route("/api/composio/accounts", get(composio_accounts))
        .route("/api/composio/connect", post(composio_connect))
        .route("/api/composio/disconnect", post(composio_disconnect))
        .route("/api/composio/apps", get(composio_apps))
        .route("/api/composio/catalog", get(composio_catalog))
        .route("/api/composio/tools", get(composio_tools))
        .route("/api/composio/tools/execute/:slug", post(composio_execute))
        .route("/api/composio/callback", get(composio_callback))
        // Web chat persistence
        .route("/api/web/chats", get(web_chats_list).post(web_chats_create))
        .route(
            "/api/web/chats/:id",
            get(web_chats_get)
                .patch(web_chats_update)
                .delete(web_chats_delete),
        )
        .route(
            "/api/web/chats/:id/messages",
            post(web_chats_add_message),
        )
        // Shared group chats (docs/plans/group-chat-with-people.md)
        .route("/api/rooms", get(rooms::http_list).post(rooms::http_create))
        .route("/api/rooms/join", post(rooms::http_join))
        .route("/api/rooms/stream", get(rooms::http_stream))
        .route("/api/rooms/:id", get(rooms::http_get))
        .route("/api/rooms/:id/invites", post(rooms::http_invite))
        .route("/api/rooms/:id/invites/:code", delete(rooms::http_revoke_invite))
        .route("/api/rooms/:id/members/:user_id", delete(rooms::http_remove_member))
        .route("/api/rooms/:id/messages", get(rooms::http_messages).post(rooms::http_post))
        .merge(auth_routes)
        .merge(demo_routes)
        .merge(log_report_routes)
        .merge(error_report_routes)
        .layer(cors)
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(tower_http::trace::DefaultMakeSpan::new().level(tracing::Level::INFO))
                .on_response(tower_http::trace::DefaultOnResponse::new().level(tracing::Level::INFO)),
        )
        .with_state(state);

    let listener = TcpListener::bind("0.0.0.0:8080").await.unwrap();
    info!("Server running on 0.0.0.0:8080");
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .await
        .unwrap();
}

#[cfg(test)]
mod router_tests {
    use super::*;

    #[test]
    fn composio_execute_reports_an_unreadable_reply_as_an_error() {
        let too_big = composio_execute_reply(true, Err(http_body::BodyError::TooLarge(http_body::LARGE)));
        assert_eq!(too_big["isError"], true);
        assert_eq!(too_big["content"][0]["text"], "Composio error: reply over 32 MB, stopped reading");
        let fine = composio_execute_reply(true, Ok("done".into()));
        assert_eq!((fine["isError"].clone(), fine["content"][0]["text"].clone()), (false.into(), "done".into()));
        assert_eq!(composio_execute_reply(false, Ok("nope".into()))["isError"], true);
    }

    fn team_user(access: bool, accepted: bool) -> AppUser {
        AppUser {
            user_id: "u1".into(),
            email: "a@b.c".into(),
            name: "A".into(),
            tier: "free".into(),
            coupon_code: None,
            stripe_customer_id: None,
            subscription_id: None,
            subscription_status: None,
            subscription_price_id: None,
            subscription_current_period_end: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            team_access: access,
            team_accepted: accepted,
            team_models: Vec::new(),
        }
    }

    #[test]
    fn team_models_need_a_key_access_and_the_notice() {
        let forbidden = |r: Result<(), (StatusCode, String)>, why: &str| {
            assert_eq!(r.unwrap_err(), (StatusCode::FORBIDDEN, why.to_string()));
        };
        // No NVIDIA key on the server: off for everyone, even the team.
        forbidden(team_gate(false, Some(&team_user(true, true))), "team_models_off");
        // Signed out, never redeemed a code, or revoked (access cleared).
        forbidden(team_gate(true, None), "team_access_required");
        forbidden(team_gate(true, Some(&team_user(false, true))), "team_access_required");
        // Access but the notice not accepted yet.
        forbidden(team_gate(true, Some(&team_user(true, false))), "team_disclosure_required");
        assert!(team_gate(true, Some(&team_user(true, true))).is_ok());
    }

    #[test]
    fn team_only_traffic_does_not_count_as_a_free_pool_user() {
        assert!(ACTIVE_FREE_USERS_SQL.contains("gr.route IS DISTINCT FROM 'team'"));
    }

    #[test]
    fn team_models_are_listed_only_with_access_and_a_key() {
        assert!(with_team_models("", team_user(true, true)).team_models.is_empty());
        assert!(with_team_models("nv", team_user(false, false)).team_models.is_empty());
        let listed = with_team_models("nv", team_user(true, false)).team_models;
        assert_eq!(listed.len(), TEAM_MODELS.len());
        assert!(listed.iter().all(|m| team_candidates(&m.id).is_some()));
        // The session JSON the app reads.
        let json = serde_json::to_value(with_team_models("nv", team_user(true, true))).unwrap();
        assert_eq!(json["team_models"][0]["id"], "zwork-team-kimi");
        assert_eq!(json["team_accepted"], true);
    }

    #[test]
    fn team_ids_only_route_to_nvidia_through_the_team_path() {
        // Not a hosted tier, so the Anthropic endpoint and the plan router
        // refuse them; and nothing else is a team model.
        for (id, _, _) in TEAM_MODELS {
            assert!(hosted_tier(id).is_none());
        }
        assert!(team_candidates("zwork-auto").is_none());
        assert!(team_candidates("moonshotai/kimi-k3.1-pro").is_none());
        // The model asked for first, the other team models as failover.
        let c = team_candidates("zwork-team-glm").unwrap();
        assert_eq!(c[0], "z-ai/glm-5.3-flash");
        assert_eq!(c.len(), TEAM_MODELS.len());
        assert!(c.iter().all(|m| !m.contains(":floor") && !m.ends_with(":free")));
        let mut body = serde_json::json!({ "model": "x" });
        prepare_upstream_body(&mut body, "x", "run-1");
        strip_openrouter_fields(&mut body);
        assert!(body.get("session_id").is_none() && body.get("usage").is_none());
    }

    #[test]
    fn stripe_renewal_keeps_a_hand_set_plan() {
        // The bug: admin set Max on a Pro subscriber, the monthly renewal
        // put them back on Pro.
        assert_eq!(effective_plan(Some("max"), "pro"), "max");
        // Not pinned: whatever they pay for.
        assert_eq!(effective_plan(None, "pro"), "pro");
        assert_eq!(effective_plan(None, "free"), "free");
        // Pinned lower than what they pay for: they keep what they pay for.
        assert_eq!(effective_plan(Some("free"), "pro"), "pro");
        // A comp outlives a cancelled subscription.
        assert_eq!(effective_plan(Some("pro"), "free"), "pro");
    }

    #[test]
    fn free_months_of_pro() {
        let day = chrono::Duration::days(1);
        let now = DateTime::parse_from_rfc3339("2026-01-31T12:00:00Z").unwrap().with_timezone(&Utc);
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);

        // Grant: months from now (month ends clamp, Jan 31 + 1 = Feb 28).
        let until = free_months_end(None, now, 1).unwrap();
        assert_eq!(until, at("2026-02-28T12:00:00Z"));
        assert_eq!(plan_with_free_months("free", Some(until), now), "pro");

        // Extend: from the current end, not from now.
        assert_eq!(free_months_end(Some(at("2026-05-01T00:00:00Z")), now, 2), Some(at("2026-07-01T00:00:00Z")));
        // An old grant that already ended: from now again.
        assert_eq!(free_months_end(Some(now - day), now, 2), Some(at("2026-03-31T12:00:00Z")));

        // Expiry: back to what they pay for, no cron needed.
        assert_eq!(plan_with_free_months("free", Some(until), until), "free");
        assert_eq!(plan_with_free_months("pro", Some(now - day), now), "pro");

        // Never lowers a paid or pinned plan.
        assert_eq!(plan_with_free_months("max", Some(until), now), "max");
        assert_eq!(plan_with_free_months("pro", Some(until), now), "pro");

        // Stripe renewal or cancellation rewrites only `tier`; the grant holds
        // until its end, then they get what the subscription pays for.
        for stripe in ["free", "pro"] {
            let tier = effective_plan(None, stripe);
            assert_eq!(plan_with_free_months(&tier, Some(until), now), "pro");
            assert_eq!(plan_with_free_months(&tier, Some(until), until + day), stripe);
        }
        let max = effective_plan(None, "max");
        assert_eq!(plan_with_free_months(&max, Some(until), now), "max");
    }

    #[test]
    fn a_second_subscription_cannot_drop_the_plan() {
        let live = Some("active");
        // Cancelling the extra subscription of someone paying twice: ignored.
        assert!(!subscription_event_applies(Some("sub_a"), live, "pro", "sub_b", false, "free"));
        // Its renewals at the same plan: ignored too.
        assert!(!subscription_event_applies(Some("sub_a"), live, "pro", "sub_b", true, "pro"));
        // A second checkout for a higher plan is an upgrade: it takes over.
        assert!(subscription_event_applies(Some("sub_a"), live, "pro", "sub_b", true, "max"));
        // The tracked subscription's own events always count, cancellation included.
        assert!(subscription_event_applies(Some("sub_a"), live, "pro", "sub_a", false, "free"));
        // No subscription yet, or the tracked one already ended: the new one counts.
        assert!(subscription_event_applies(None, None, "free", "sub_b", true, "pro"));
        assert!(subscription_event_applies(Some("sub_a"), Some("canceled"), "free", "sub_b", true, "pro"));
    }

    #[test]
    fn changing_the_plan_edits_the_one_they_have() {
        let sub = serde_json::json!({ "id": "sub_1", "items": { "data": [{ "id": "si_1", "price": { "id": "price_pro" } }] } });
        let ask = plan_change_params(&sub, "price_max", "https://x/ok").unwrap();
        let get = |key: &str| ask.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(get("flow_data[type]"), Some("subscription_update_confirm"));
        assert_eq!(get("flow_data[subscription_update_confirm][subscription]"), Some("sub_1"));
        assert_eq!(get("flow_data[subscription_update_confirm][items][0][id]"), Some("si_1"));
        assert_eq!(get("flow_data[subscription_update_confirm][items][0][price]"), Some("price_max"));
        assert_eq!(get("flow_data[after_completion][redirect][return_url]"), Some("https://x/ok"));
        // The plan they already have: nothing to confirm, the portal itself opens.
        assert!(plan_change_params(&sub, "price_pro", "https://x/ok").is_none());
        // A plan with a failed payment is still a plan; an ended one isn't.
        assert!(["active", "trialing", "past_due", "unpaid", "paused"].iter().all(|s| subscription_is_live(s)));
        assert!(!["canceled", "incomplete", "incomplete_expired", ""].iter().any(|s| subscription_is_live(s)));
    }

    #[test]
    fn one_person_signing_in_from_web_and_desktop_gets_one_row() {
        let new = |id| match_sign_in(id, None, false, None, Some(true));
        // First sign-in anywhere: a new row.
        assert_eq!(new("ba_123"), SignInMatch::New);
        // The same id again: that row.
        assert_eq!(match_sign_in("ba_123", None, true, Some("ba_123".into()), Some(true)), SignInMatch::Existing("ba_123".into()));
        // The other app's id with the same email: link it, no second row.
        assert_eq!(
            match_sign_in("google_987", None, false, Some("ba_123".into()), Some(true)),
            SignInMatch::LinkTo("ba_123".into())
        );
        // A provider that doesn't say links as before.
        assert_eq!(
            match_sign_in("google_987", None, false, Some("ba_123".into()), None),
            SignInMatch::LinkTo("ba_123".into())
        );
        // An unverified email never joins someone's account or claims the email.
        assert_eq!(match_sign_in("google_987", None, false, Some("ba_123".into()), Some(false)), SignInMatch::Unverified);
        assert_eq!(match_sign_in("google_987", None, false, None, Some(false)), SignInMatch::Unverified);
        // Someone already signed in before keeps working.
        assert_eq!(
            match_sign_in("google_987", None, true, Some("google_987".into()), Some(false)),
            SignInMatch::Existing("google_987".into())
        );
        // Once linked, that id always means the first row, whatever the email.
        assert_eq!(
            match_sign_in("google_987", Some("ba_123".into()), false, None, Some(true)),
            SignInMatch::Existing("ba_123".into())
        );
        // A linked id that also has an old row of its own (left from before
        // the merge) still goes to the linked row.
        assert_eq!(
            match_sign_in("google_987", Some("ba_123".into()), true, Some("google_987".into()), Some(true)),
            SignInMatch::Existing("ba_123".into())
        );
    }

    #[test]
    fn image_route_picks_model_by_plan_and_need() {
        let none = |_: &str| None;
        assert_eq!(image_route("free", false, false, none).unwrap(), ("image-free", "bytedance-seed/seedream-5-0-flash".to_string()));
        // The cheapest tier never reaches the dearer model.
        assert_eq!(image_route("free", true, false, none).unwrap().1, "bytedance-seed/seedream-5-0-flash");
        assert_eq!(image_route("pro", false, false, none).unwrap(), ("image", "bytedance-seed/seedream-5-5".to_string()));
        assert_eq!(image_route("max", true, false, none).unwrap(), ("image-exact", "openai/gpt-image-2.6-flare".to_string()));
        let env = |k: &str| (k == "ZWORK_IMAGE_MODEL").then(|| "x/y".to_string());
        assert_eq!(image_route("pro", false, false, env).unwrap().1, "x/y");
        let blank = |_: &str| Some("  ".to_string());
        assert_eq!(image_route("pro", true, false, blank).unwrap().1, "openai/gpt-image-2.6-flare");
        assert_eq!(image_route("pro", false, true, none).unwrap(), ("image-gif", "openai/gpt-image-2.6-flare".to_string()));
        assert_eq!(image_route("free", false, true, none), None);
    }

    #[test]
    fn flare_routes_use_the_images_api() {
        let (path, body) = image_upstream("image-exact", "m", "p", "1:1");
        assert_eq!((path, body.get("output_format")), ("images", None));
        let (path, body) = image_upstream("image-gif", "m", "p", "1:1");
        assert_eq!((path, body["output_format"].as_str()), ("images", Some("gif")));
        assert_eq!(image_upstream("image", "m", "p", "1:1").0, "chat/completions");
        assert_eq!(image_upstream("image-free", "m", "p", "1:1").0, "chat/completions");
    }

    #[test]
    fn reads_generated_image_from_openrouter_response() {
        let ok = serde_json::json!({"choices":[{"message":{"images":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]}}]});
        assert_eq!(first_generated_image(&ok).as_deref(), Some("data:image/png;base64,AAAA"));
        let text_only = serde_json::json!({"choices":[{"message":{"content":"sorry"}}]});
        assert_eq!(first_generated_image(&text_only), None);
        let bad_scheme = serde_json::json!({"choices":[{"message":{"images":[{"image_url":{"url":"file:///etc/passwd"}}]}}]});
        assert_eq!(first_generated_image(&bad_scheme), None);
        let gif = serde_json::json!({"data":[{"b64_json":"R0lG","media_type":"image/gif"}],"usage":{"cost":0.04}});
        assert_eq!(first_generated_image(&gif).as_deref(), Some("data:image/gif;base64,R0lG"));
        assert_eq!(usage_cost(&gif), Some(0.04));
        assert_eq!(redact_image_data(&gif)["data"][0]["b64_json"], "[image data redacted]");
    }

    #[test]
    fn zwork_free_refuses_when_every_free_model_is_on_hold() {
        let now = Utc::now();
        let models = vec!["a/x:free".to_string(), "b/y:free".to_string()];
        let mut holds = std::collections::BTreeMap::new();
        assert!(!all_free_on_hold(&holds, &models, now));
        holds.insert("a/x:free".to_string(), now + Duration::seconds(60));
        assert!(!all_free_on_hold(&holds, &models, now), "one model still free to try");
        holds.insert("b/y:free".to_string(), now + Duration::seconds(60));
        assert!(all_free_on_hold(&holds, &models, now));
        let mut account = std::collections::BTreeMap::new();
        account.insert(FREE_ROUTE.to_string(), now + Duration::seconds(60));
        assert!(all_free_on_hold(&account, &models, now), "account-wide hold covers every model");
        account.insert(FREE_ROUTE.to_string(), now - Duration::seconds(1));
        assert!(!all_free_on_hold(&account, &models, now), "an expired hold doesn't count");
    }

    #[test]
    fn zwork_free_only_tries_free_models() {
        let free_tier = hosted_tier("zwork-free").unwrap();
        assert_eq!(free_tier.plan, "free");
        let list = free_model_list(None);
        let models = route_models(&list, Route::Free, free_tier);
        assert_eq!(models, list);
        assert!(!models.is_empty() && models.iter().all(|m| m.ends_with(":free")));
        // With nothing free to try it tries nothing, rather than paid Flash.
        assert!(route_models(&[], Route::Free, free_tier).is_empty());
        // zwork-auto keeps its paid fallback.
        let auto = hosted_tier("zwork-auto").unwrap();
        assert!(route_models(&list, Route::Free, auto).len() > list.len());
        let (status, code) = upstreams_failed(free_tier, &["x".into()]);
        assert_eq!((status, code.as_str()), (StatusCode::SERVICE_UNAVAILABLE, "free_models_busy"));
        assert_eq!(upstreams_failed(auto, &["x".into()]).0, StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn router_says_when_its_own_account_is_the_problem() {
        let auto = hosted_tier("zwork-auto").unwrap();
        let f = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let credit = f(&[r#"OpenRouter:a 402 {"error":{"code":402}}"#, "OpenRouter:b unreachable: timeout"]);
        let (status, body) = upstreams_failed(auto, &credit);
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(body.starts_with("router_out_of_credit; router_upstreams_failed: OpenRouter:a 402"), "{body}");
        assert!(upstreams_failed(auto, &f(&["OpenRouter:a 401 {}", "OpenRouter:b 404 {}"])).1.starts_with("router_key_rejected; "));
        assert!(upstreams_failed(auto, &f(&["OpenRouter:a 403 {}", "OpenRouter:b 403 {}"])).1.starts_with("router_key_rejected; "));
        // One moderation 403 among others is about the request, not the key.
        assert!(upstreams_failed(auto, &f(&["OpenRouter:a 403 {}", "OpenRouter:b 404 {}"])).1.starts_with("router_upstreams_failed: "));
        // Out of credit beats "free models busy" on zwork-free.
        let free = hosted_tier("zwork-free").unwrap();
        assert_eq!(upstreams_failed(free, &f(&["OpenRouter:a:free 402 {}"])).0, StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn tiers_resolve_aliases_and_legacy_ids() {
        for old in ["zwork-flash", "zwork-pro", "zwork-ultra", "zwork-ultimate", "z-ai/glm-5.3-flash"] {
            assert_eq!(hosted_tier(old).unwrap().alias, "zwork-auto");
        }
        assert_eq!(hosted_tier("zwork-apex").unwrap().plan, "pro");
        assert!(hosted_tier("gpt-4o").is_none());
        for route in [Route::Flash, Route::Vision, Route::Escalated, Route::AbLuna, Route::AbHaiku, Route::AbGlm, Route::Apex] {
            assert_eq!(Route::parse(route.as_str()), Some(route));
            assert!(route.candidates().iter().all(|m| m.ends_with(":floor")));
        }
        // The free route falls back to the whole paid Flash lineup, so a
        // spent free quota never fails the request.
        assert_eq!(Route::parse("free"), Some(Route::Free));
        assert_eq!(Route::Free.candidates(), Route::Flash.candidates());
        assert_eq!(Route::Flash.candidates(), [DEEPSEEK_1214, GLM_FLASH, DEEPSEEK_1017]);
        assert_eq!(Route::AbHaiku.candidates()[0], CLAUDE_HAIKU);
        assert_eq!(Route::Escalated.candidates()[0], MIMO_PRO);
        assert_eq!(Route::Vision.candidates()[0], GEMINI_FLASH);
    }

    #[test]
    fn free_model_list_defaults_and_env_override() {
        assert_eq!(free_model_list(None), FREE_MODELS);
        assert_eq!(free_model_list(Some(" ")), FREE_MODELS);
        assert_eq!(free_model_list(Some("a:free, b:free,")), ["a:free", "b:free"]);
        // Paid ids (typos included) are dropped; none left means the default.
        assert_eq!(free_model_list(Some("a:free, z-ai/glm-5.3, b:fre")), ["a:free"]);
        assert_eq!(free_model_list(Some("z-ai/glm-5.3")), FREE_MODELS);
        assert!(FREE_MODELS.iter().all(|m| m.ends_with(":free")));
        assert_eq!(FREE_MODELS[0], "nvidia/nemotron-3-ultra-550b-a55b:free");
    }

    #[test]
    fn openrouter_429_holds_every_free_model_until_reset() {
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let reset_ms = (now + Duration::minutes(5)).timestamp_millis().to_string();
        let body = r#"{"error":{"code":429,"message":"Rate limit exceeded: free-models-per-day"}}"#;
        let hold = |reset: Option<&str>, body: &str| free_hold("a:free", StatusCode::TOO_MANY_REQUESTS, reset, body, now).unwrap();
        let (key, until) = hold(Some(&reset_ms), body);
        assert_eq!((key.as_str(), until), (FREE_ROUTE, now + Duration::minutes(5)));
        // Seconds also read right; a missing or stale header holds for 60s.
        let reset_s = (now + Duration::minutes(5)).timestamp().to_string();
        assert_eq!(hold(Some(&reset_s), body).1, now + Duration::minutes(5));
        assert_eq!(hold(None, body).1, now + Duration::seconds(60));
        assert_eq!(hold(Some("1"), "").1, now + Duration::seconds(60));
        // Odd values can't overflow; they fall back to 60s or the 1-day cap.
        assert_eq!(hold(Some(&i64::MIN.to_string()), "").1, now + Duration::seconds(60));
        assert_eq!(hold(Some("-99999999999"), "").1, now + Duration::seconds(60));
        assert_eq!(hold(Some(&i64::MAX.to_string()), "").1, now + Duration::seconds(60));
        assert_eq!(hold(Some("99999999999"), "").1, now + Duration::days(1));
        // Other errors and paid models hold nothing.
        assert!(free_hold("a:free", StatusCode::BAD_GATEWAY, None, "", now).is_none());
        assert!(free_hold(DEEPSEEK_FLASH, StatusCode::TOO_MANY_REQUESTS, None, "", now).is_none());

        let holds = std::collections::BTreeMap::from([(key, until)]);
        assert_eq!(free_on_hold(&holds, "b:free", now), Some(until));
        assert_eq!(free_on_hold(&holds, "b:free", until), None); // reset reached
        assert_eq!(free_on_hold(&holds, DEEPSEEK_FLASH, now), None); // paid models never wait
    }

    #[test]
    fn provider_429_holds_only_that_model_briefly() {
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let body = r#"{"error":{"code":429,"message":"Provider returned error","metadata":{"provider_code":429,"provider_name":"Chutes"}}}"#;
        let (key, until) = free_hold("a:free", StatusCode::TOO_MANY_REQUESTS, Some("99999999999999"), body, now).unwrap();
        assert_eq!((key.as_str(), until), ("a:free", now + Duration::seconds(60)));
        // A free model that's gone (404) is held the same way.
        assert_eq!(free_hold("a:free", StatusCode::NOT_FOUND, None, "", now), Some(("a:free".to_string(), now + Duration::seconds(60))));
        let holds = std::collections::BTreeMap::from([(key, until)]);
        assert!(free_on_hold(&holds, "a:free", now).is_some());
        assert!(free_on_hold(&holds, "b:free", now).is_none());
    }

    #[test]
    fn free_route_has_a_daily_cap_per_user() {
        assert!(free_route_allowed(0, 100));
        assert!(free_route_allowed(99, 100));
        assert!(!free_route_allowed(100, 100));
        assert!(!free_route_allowed(0, 0)); // cap 0: nobody gets the free route
    }

    #[test]
    fn free_calls_are_counted_at_zero_cost() {
        assert_eq!(estimate_cost("google/gemma-4-31b-it:free", Some(1000), Some(1000)), Some(0.0));
    }

    #[test]
    fn free_plan_starts_on_free_models_unless_turned_off() {
        assert_eq!(base_route(true, false, true, false), Route::Free);
        assert_eq!(base_route(true, false, false, false), Route::Flash); // ROUTER_FREE_MODELS=0
        assert_eq!(base_route(true, true, true, false), Route::Flash); // paid plan
        assert_eq!(base_route(false, false, true, false), Route::Flash); // public demo
    }

    #[test]
    fn free_plan_calls_with_a_new_image_go_to_flash() {
        let screenshot = serde_json::json!({ "messages": [
            { "role": "user", "content": "what's on my screen?" },
            { "role": "assistant", "content": "", "tool_calls": [{ "id": "c1" }] },
            { "role": "tool", "tool_call_id": "c1", "content": [{ "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } }] },
        ]});
        let mut later = screenshot.clone();
        let msgs = later["messages"].as_array_mut().unwrap();
        msgs.push(serde_json::json!({ "role": "assistant", "content": "It shows a spreadsheet." }));
        msgs.push(serde_json::json!({ "role": "user", "content": "thanks" }));
        assert_eq!(base_route(true, false, true, latest_has_images(&screenshot)), Route::Flash);
        // Once the model has replied, the old screenshot no longer counts.
        assert_eq!(base_route(true, false, true, latest_has_images(&later)), Route::Free);
    }

    #[test]
    fn ab_slice_is_about_the_configured_share() {
        let hits = (0..10_000).filter(|i| ab_route(&format!("run-{i}"), 5).is_some()).count();
        assert!((300..=700).contains(&hits), "{hits}");
        assert!((0..1000).all(|i| ab_route(&format!("run-{i}"), 0).is_none()));
        assert!(ab_route("", 100).is_none());
        let haiku = (0..3000).filter(|i| ab_route(&format!("run-{i}"), 100) == Some(Route::AbHaiku)).count();
        assert!((700..=1300).contains(&haiku), "{haiku}");
    }

    #[test]
    fn images_and_tools_are_detected_in_both_shapes() {
        let openai = serde_json::json!({ "tools": [{}], "messages": [
            { "role": "user", "content": [{ "type": "text", "text": "what is this" }, { "type": "image_url", "image_url": { "url": "data:" } }] },
        ]});
        assert!(request_has_images(&openai) && request_has_tools(&openai));
        assert_eq!(classifier_input(&openai), "what is this");
        let anthropic = serde_json::json!({ "messages": [
            { "role": "user", "content": [{ "type": "tool_result", "content": [{ "type": "image", "source": {} }] }] },
        ]});
        assert!(request_has_images(&anthropic) && !request_has_tools(&anthropic));
        assert!(!request_has_images(&serde_json::json!({ "messages": [{ "role": "user", "content": "hi" }] })));
    }

    #[test]
    fn only_new_images_count() {
        let shot = serde_json::json!({ "role": "tool", "content": [{ "type": "image_url", "image_url": { "url": "data:" } }] });
        let reply = serde_json::json!({ "role": "assistant", "content": "clicked" });
        let text = serde_json::json!({ "role": "tool", "content": "ok" });
        assert!(latest_has_images(&serde_json::json!({ "messages": [reply.clone(), shot.clone()] })));
        assert!(!latest_has_images(&serde_json::json!({ "messages": [shot.clone(), reply.clone(), text.clone()] })), "old screenshot");
        assert!(latest_has_images(&serde_json::json!({ "messages": [shot.clone()] })));
        assert!(!latest_has_images(&serde_json::json!({ "messages": [] })));
    }

    #[test]
    fn classifier_reads_what_the_user_typed() {
        let prefix = "<turn-context>\n<current-time>2026-11-25 10:00:00</current-time>\n</turn-context>";
        let work = "## Work done so far\n".to_string() + &"earlier step. ".repeat(400);
        let plain = serde_json::json!({ "messages": [
            { "role": "user", "content": format!("{prefix}\n\n{work}\n\nrename this file") },
        ]});
        let input = classifier_input(&plain);
        assert!(input.ends_with("rename this file"));
        assert!(!input.contains("<turn-context>"));
        assert!(input.chars().count() <= 2000);

        // With attachments the app's context is the last text block.
        let blocks = serde_json::json!({ "messages": [
            { "role": "user", "content": [
                { "type": "text", "text": "summarise the attached report" },
                { "type": "image_url", "image_url": { "url": "data:" } },
                { "type": "text", "text": format!("{prefix}\n\n## News headlines\nx") },
            ]},
        ]});
        assert_eq!(classifier_input(&blocks), "summarise the attached report");
        assert_eq!(classifier_input(&serde_json::json!({ "messages": [{ "role": "user", "content": "hi" }] })), "hi");
        assert_eq!(strip_turn_context("a</turn-context>b<turn-context>"), "a</turn-context>b<turn-context>");
    }

    #[test]
    fn classifier_escalations_hand_back_once() {
        assert!(should_hand_back(Some("classifier"), 6, false, false, 6));
        assert!(!should_hand_back(Some("classifier"), 5, false, false, 6));
        assert!(!should_hand_back(Some("classifier"), 9, true, false, 6), "only once");
        assert!(!should_hand_back(Some("classifier"), 9, false, true, 6), "images stay");
        assert!(!should_hand_back(Some("repeated_tool_call"), 20, false, false, 6), "struggling runs stay");
        assert!(!should_hand_back(None, 20, false, false, 6));
        assert!(!should_hand_back(Some("classifier"), 20, false, false, 0), "0 turns it off");
    }

    #[test]
    fn background_calls_are_never_new_tasks() {
        let mut headers = HeaderMap::new();
        assert!(request_kind_from_headers(&headers) == RequestKind::Root);
        headers.insert("x-zwork-trigger", "background".parse().unwrap());
        assert!(request_kind_from_headers(&headers) == RequestKind::Continuation);
        headers.insert("x-zwork-trigger", "chat".parse().unwrap());
        assert!(request_kind_from_headers(&headers) == RequestKind::Root);
    }

    #[test]
    fn struggling_runs_escalate() {
        let call = |args: &str| serde_json::json!({ "role": "assistant", "tool_calls": [{ "function": { "name": "read", "arguments": args } }] });
        let result = |text: &str| serde_json::json!({ "role": "tool", "content": text });
        let looping = serde_json::json!({ "messages": [call("a"), result("ok"), call("a"), result("ok"), call("a"), result("ok")] });
        assert_eq!(should_escalate(&struggle_signals(&looping), 3, 40), Some("repeated_tool_call"));

        let erroring = serde_json::json!({ "messages": [
            call("a"), result("Error: no such file"), call("b"), result("command failed with exit 1"),
            call("c"), result("Error: permission denied"),
        ]});
        assert_eq!(should_escalate(&struggle_signals(&erroring), 3, 40), Some("tool_errors"));

        let anthropic = serde_json::json!({ "messages": [{ "role": "user", "content": [
            { "type": "tool_result", "is_error": true, "content": "x" },
            { "type": "tool_result", "is_error": true, "content": "y" },
            { "type": "tool_result", "is_error": true, "content": "z" },
        ]}]});
        assert_eq!(struggle_signals(&anthropic).recent_errors, 3);

        // Look, act, look again: the same capture between actions is fine.
        let named = |name: &str, args: &str| serde_json::json!({ "role": "assistant", "tool_calls": [{ "function": { "name": name, "arguments": args } }] });
        let observing = serde_json::json!({ "messages": [
            named("desktop_capture", "{}"), result("tree"), named("desktop_key", "1"), result("ok"),
            named("desktop_capture", "{}"), result("tree"), named("desktop_key", "2"), result("ok"),
            named("desktop_capture", "{}"), result("tree"),
        ]});
        assert_eq!(struggle_signals(&observing).repeated_call, 1);
        assert_eq!(should_escalate(&struggle_signals(&observing), 10, 60), None);

        let healthy = serde_json::json!({ "messages": [call("a"), result("ok"), call("b"), result("done")] });
        assert_eq!(should_escalate(&struggle_signals(&healthy), 3, 40), None);
        assert_eq!(should_escalate(&struggle_signals(&healthy), 40, 40), Some("long_run"));
        assert_eq!(should_escalate(&struggle_signals(&healthy), 400, 0), None);
    }

    #[test]
    fn cache_session_follows_the_chat_not_the_run() {
        let mut headers = HeaderMap::new();
        assert_eq!(cache_session_id(&headers, "run-1"), "run-1");
        headers.insert("x-zwork-chat-id", "chat-9".parse().unwrap());
        assert_eq!(cache_session_id(&headers, "run-1"), "chat-9");
        assert_eq!(cache_session_id(&headers, "run-2"), "chat-9");
    }

    #[test]
    fn upstream_body_gets_model_usage_and_effort() {
        let mut body = serde_json::json!({ "model": "zwork-auto", "reasoning_effort": "high" });
        prepare_upstream_body(&mut body, MIMO_PRO, "run-1");
        assert_eq!(body["model"], MIMO_PRO);
        assert_eq!(body["usage"]["include"], true);
        assert_eq!(body["reasoning"]["effort"], "high");
        assert!(body.get("reasoning_effort").is_none());
        assert_eq!(body["session_id"], "run-1");

        // Sol can't run with reasoning off; drop the request to disable it.
        for off in [serde_json::json!({ "effort": "none" }), serde_json::json!({ "enabled": false })] {
            let mut body = serde_json::json!({ "model": "zwork-apex", "reasoning": off });
            prepare_upstream_body(&mut body, GPT_SOL, "");
            assert!(body.get("reasoning").is_none());
        }
        let mut body = serde_json::json!({ "model": "zwork-auto", "reasoning": { "effort": "none" } });
        prepare_upstream_body(&mut body, DEEPSEEK_FLASH, "run-1");
        assert_eq!(body["reasoning"]["effort"], "none");
        let mut body = serde_json::json!({ "session_id": "client" });
        prepare_upstream_body(&mut body, DEEPSEEK_FLASH, "run-1");
        assert_eq!(body["session_id"], "client");
    }

    #[test]
    fn sse_usage_reads_openai_and_anthropic_shapes() {
        let mut u = StreamUsage::default();
        absorb_sse_usage(r#"data: {"usage":{"prompt_tokens":100,"completion_tokens":20,"cost":0.0012}}"#, &mut u);
        assert_eq!((u.prompt_tokens, u.completion_tokens, u.cost_usd), (Some(100), Some(20), Some(0.0012)));

        let mut u = StreamUsage::default();
        absorb_sse_usage(r#"data: {"type":"message_start","message":{"usage":{"input_tokens":50,"output_tokens":1}}}"#, &mut u);
        absorb_sse_usage(r#"data: {"type":"message_delta","usage":{"output_tokens":9,"cost":0.0003}}"#, &mut u);
        assert_eq!((u.prompt_tokens, u.completion_tokens, u.cost_usd), (Some(50), Some(9), Some(0.0003)));
    }

    #[tokio::test]
    async fn the_count_is_asked_once_and_a_failure_keeps_the_last_answer() {
        let slot = Remembered::const_new(None);
        let long = std::time::Duration::from_secs(300);
        let fails = || async { Err(sqlx::Error::PoolTimedOut) };
        assert_eq!(remembered(&slot, long, fails()).await, None);
        assert_eq!(remembered(&slot, long, async { Ok(7) }).await, Some(7));
        assert_eq!(remembered(&slot, long, async { Ok(8) }).await, Some(7), "still fresh");
        let old = std::time::Duration::ZERO;
        assert_eq!(remembered(&slot, old, fails()).await, Some(7));
        assert_eq!(remembered(&slot, old, async { Ok(8) }).await, Some(8));
    }

    #[tokio::test]
    async fn a_database_that_is_down_never_signs_people_out() {
        let nobody_listens = PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(200))
            .connect_lazy("postgres://127.0.0.1:1/none")
            .unwrap();
        let answer = app_user_from_desktop_token(&nobody_listens, "some-login").await;
        assert_eq!(answer.err(), Some(StatusCode::SERVICE_UNAVAILABLE));
    }

    #[test]
    fn estimate_cost_strips_floor_suffix() {
        let c = estimate_cost("openai/gpt-6.2-sol:floor", Some(1_000_000), Some(0)).unwrap();
        assert!((c - 1.0).abs() < 1e-9);
    }
}
