use crate::http_body::{self, CappedBody};
use axum::{
    extract::{Path, Query},
    response::sse::{Event, Sse},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::convert::Infallible;
use tokio_stream::StreamExt;

use crate::chatstore;
use crate::harness::providers::catalog;
use crate::harness::types::Api;
use crate::settings;
use crate::agent::run_agent_turn;

// Request body schemas
#[derive(Deserialize)]
pub struct CreateChatRequest {
    pub title: Option<String>,
    pub model: Option<String>,
    pub project_id: Option<String>,
    pub crew_id: Option<String>,
    /// A crew group chat: 1 to 4 members.
    #[serde(default)]
    pub crew_ids: Vec<String>,
}

#[derive(Deserialize)]
pub struct PatchChatRequest {
    pub title: Option<String>,
    pub project_id: Option<String>,
    pub crew_id: Option<String>,
}

#[derive(Deserialize)]
pub struct PatchMessageRequest {
    pub content: Option<Value>,
    #[serde(default)]
    pub activities: Option<Vec<Value>>,
}

#[derive(Deserialize, Debug)]
pub struct ChatStreamRequest {
    pub chat_id: Option<String>,
    #[serde(default)]
    pub run_id: String,
    pub message: String,
    /// Group chat: answer this existing user message again (regenerate) instead of adding a new one.
    #[serde(default)]
    pub answer_row: Option<String>,
    pub model: Option<String>,
    pub project_id: Option<String>,
    pub crew_id: Option<String>,
    /// Caller-provided title for a newly created chat.
    #[serde(default)]
    pub new_chat_title: Option<String>,
    #[serde(default)]
    pub plan_mode: bool,
    #[serde(default)]
    pub auto_approve_destructive: bool,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Whether the assistant should render rich artifacts. Defaults to true
    /// (the Python backend's default) to preserve the artifact UX.
    #[serde(default = "default_true")]
    pub artifact_mode: bool,
    /// When true, the message is grounded with live web-search results.
    #[serde(default)]
    pub web_search_enabled: bool,
    /// Reasoning effort from the prompt bar: low, medium, high, xhigh or max.
    #[serde(default)]
    pub effort: Option<String>,
    /// What the user has open next to the chat (the Finance tab's selected stock).
    #[serde(default)]
    pub screen_context: Option<String>,
    /// The press on an action card this message follows (a finished connect).
    /// Recorded on the card, and the next turn gets a trusted note about it.
    #[serde(default)]
    pub card_answer: Option<CardAnswer>,
    /// From the Chrome side panel: its tab and the tabs the user added.
    #[serde(default)]
    pub browser_scope: Option<crate::browser_scope::ScopeRequest>,
    /// When talking to one of the user's motes, its id (adds the mote's voice
    /// and standing focus to the turn and links the chat to the mote).
    #[serde(default)]
    pub mote_id: Option<String>,
    /// When talking in a mote party (group chat), its id. Each member mote
    /// that should answer gets its own turn in the same conversation.
    #[serde(default)]
    pub mote_party_id: Option<String>,
}

#[derive(Deserialize, Debug)]
pub struct CardAnswer {
    pub card_id: String,
    pub value: String,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize, Debug, Clone)]
#[allow(dead_code)]
pub struct Attachment {
    pub client_id: Option<String>,
    pub name: String,
    pub path: String,
    pub mime: String,
    pub kind: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub data_url: Option<String>,
}

impl Attachment {
    /// Best-effort locator for prompt framing: prefer the on-disk path, then
    /// any data URL, then the original (often relative) path string.
    pub fn path_or_url(&self) -> String {
        if !self.path.is_empty() {
            self.path.clone()
        } else if let Some(u) = &self.data_url {
            if u.len() > 60 {
                format!("{}…", &u[..60])
            } else {
                u.clone()
            }
        } else {
            "(no path)".to_string()
        }
    }
}

// REST Handlers
pub async fn health() -> impl IntoResponse {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

/// Whether the zbctl Chrome extension WebSocket is currently connected. The
/// Settings UI polls this to show live browser-bridge connection state.
pub async fn browser_bridge_status() -> impl IntoResponse {
    let version = crate::browser_bridge::extension_version().await;
    Json(json!({
        "connected": version.is_some(),
        "paired": crate::extension_pair::paired_key().is_some(),
        "version": version.clone().flatten(),
        "outdated": version.is_some_and(|v| crate::browser_bridge::extension_outdated(v.as_deref())),
        "app_version": env!("CARGO_PKG_VERSION"),
        "update": crate::browser_bridge::update_state().await,
    }))
}

/// Desktop-control permission status (Accessibility + Screen Recording) as
/// macOS holds it for "zWork Desktop Control". Read-only and shows nothing to
/// the user, so the Settings and onboarding cards poll it. `driver_ok` is false
/// when this build has no helper.
pub async fn desktop_status() -> impl IntoResponse {
    Json(crate::cua::check_permissions(false).await.unwrap_or_else(|e| {
        crate::cua::PermissionStatus {
            driver_ok: false,
            accessibility: false,
            screen_recording: false,
            source: String::new(),
            error: e,
            old_driver: false,
        }
    }))
}

/// Ask macOS for the first missing desktop-control permission, for "zWork
/// Desktop Control". One system prompt at most per call. Returns the status
/// after.
pub async fn desktop_grant() -> impl IntoResponse {
    Json(crate::cua::check_permissions(true).await.unwrap_or_else(|e| {
        crate::cua::PermissionStatus {
            driver_ok: false,
            accessibility: false,
            screen_recording: false,
            source: String::new(),
            error: e,
            old_driver: false,
        }
    }))
}

/// List on-screen windows for the "Share Window" picker.
pub async fn list_windows() -> impl IntoResponse {
    match crate::cua::list_on_screen_windows().await {
        Ok(wins) => Json(json!({ "windows": wins })),
        Err(e) => {
            tracing::warn!("list_windows failed: {}", e);
            Json(json!({ "windows": [], "error": e }))
        }
    }
}

/// Capture a screenshot of a specific window for the "Share Window" feature.
/// Returns the PNG as base64 so the frontend can inject it as an image
/// attachment. On macOS this needs Screen Recording for "zWork Desktop Control".
pub async fn capture_window(
    axum::extract::Path(window_id): axum::extract::Path<i64>,
) -> impl IntoResponse {
    match crate::cua::capture_window_screenshot(window_id).await {
        Ok(path) => {
            // Read the PNG and base64-encode it.
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let b64 = BASE64.encode(&bytes);
                    // Clean up the temp file.
                    let _ = std::fs::remove_file(&path);
                    Json(json!({ "data_url": format!("data:image/png;base64,{}", b64), "mime": "image/png" }))
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&path);
                    Json(json!({ "error": format!("Failed to read screenshot: {}", e) }))
                }
            }
        }
        Err(e) => Json(json!({ "error": e })),
    }
}

pub async fn me() -> impl IntoResponse {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| ".".to_string());
    let os_name = std::env::consts::OS;
    let name = display_name();
    
    Json(json!({
        "name": name,
        "os": os_name,
        "cwd": cwd,
    }))
}

pub fn display_name() -> String {
    let chosen = settings::load_profile().name;
    if !chosen.trim().is_empty() {
        return chosen.trim().to_string();
    }
    let p = crate::paths::onboarding_path();
    if p.exists() {
        if let Ok(content) = std::fs::read_to_string(&p) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(name) = val.get("display_name").and_then(|v| v.as_str()) {
                    // "rWork User" is what older builds saved for a blank name.
                    if !name.trim().is_empty() && name != "rWork User" {
                        return name.to_string();
                    }
                }
            }
        }
    }
    
    if let Ok(user) = std::env::var("USER").or_else(|_| std::env::var("USERNAME")) {
        if !user.trim().is_empty() {
            return user.trim().to_string();
        }
    }
    
    "friend".to_string()
}

fn read_claude_code_env() -> std::collections::HashMap<String, String> {
    let home = match dirs::home_dir() {
        Some(h) => h,
        None => return std::collections::HashMap::new(),
    };
    let path = home.join(".claude").join("settings.json");
    if !path.exists() {
        return std::collections::HashMap::new();
    }
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(_) => return std::collections::HashMap::new(),
    };
    let val: serde_json::Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(_) => return std::collections::HashMap::new(),
    };
    let mut out = std::collections::HashMap::new();
    if let Some(env) = val.get("env").and_then(|e| e.as_object()) {
        for (k, v) in env {
            let val_str = match v {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            out.insert(k.clone(), val_str);
        }
    }
    out
}

/// The name the app shows for a model, by its id in settings. The chat's
/// backup note uses it too, so both say the same thing. None when the id
/// isn't one of the user's models.
pub(crate) fn model_display_name(product_id: &str, s: &crate::settings::Settings) -> Option<String> {
    if product_id == "__claude_code__" {
        return Some(claude_code_name(&read_claude_code_model().unwrap_or_default()));
    }
    if product_id == crate::direct::CLAUDE_ID {
        return Some("Claude Code".to_string());
    }
    if product_id == crate::direct::CODEX_ID {
        return Some("Codex".to_string());
    }
    if let Some(slug) = product_id.strip_prefix("opencode-go:").or_else(|| product_id.strip_prefix("opencode:")) {
        if let Some(m) = catalog::global().provider("opencode-go").and_then(|p| p.model(slug)) {
            return Some(m.name.clone());
        }
    }
    if let Some(slug) = product_id.strip_prefix(crate::chatgpt::MODEL_PREFIX) {
        return crate::chatgpt::models().into_iter().find(|m| m.slug == slug).map(|m| m.name);
    }
    s.custom_models.iter().find(|m| m.id == product_id).map(|m| saved_model_name(m).to_string())
}

/// Hosted lineup names are fixed (same as the app's HOSTED_MODELS); older
/// onboarding saved the slug "zwork-auto · zWork" as the name.
fn saved_model_name(m: &crate::settings::CustomModel) -> &str {
    match (m.credential.as_str(), m.id.as_str()) {
        ("zwork_router", "zwork-auto") => "zWork",
        ("zwork_router", "zwork-apex") => "Apex",
        ("zwork_router", "zwork-free") => "zWork free",
        _ => m.name.as_str(),
    }
}

/// Name the Claude Code sign-in after the model it runs when the catalog
/// knows it; "Local credentials" says where it comes from, not what it is.
fn claude_code_name(cc_model: &str) -> String {
    catalog::global()
        .find_model(cc_model)
        .map_or_else(|| "Local credentials".to_string(), |m| m.name.clone())
}

/// The model Claude Code would use, by its rules: `ANTHROPIC_MODEL` (process
/// env, then settings env) over the `model` setting, and aliases (`opus`,
/// `sonnet[1m]`, ...) through `ANTHROPIC_DEFAULT_<ALIAS>_MODEL`.
pub fn read_claude_code_model() -> Option<String> {
    let env = read_claude_code_env();
    let var = |k: &str| std::env::var(k).ok().or_else(|| env.get(k).cloned()).filter(|v| !v.trim().is_empty());
    let setting = || -> Option<String> {
        let path = dirs::home_dir()?.join(".claude").join("settings.json");
        let val: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        val.get("model").and_then(|m| m.as_str()).map(str::to_string)
    };
    let chosen = var("ANTHROPIC_MODEL").or_else(setting)?;
    Some(resolve_claude_alias(&chosen, var))
}

fn resolve_claude_alias(model: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let base = model.trim().trim_end_matches("[1m]");
    let (key, fallback) = match base {
        "opus" | "opusplan" => ("ANTHROPIC_DEFAULT_OPUS_MODEL", "claude-opus-5-5"),
        "sonnet" | "default" => ("ANTHROPIC_DEFAULT_SONNET_MODEL", "claude-sonnet-5-5"),
        "haiku" => ("ANTHROPIC_DEFAULT_HAIKU_MODEL", "claude-haiku-4-5-20251001"),
        _ => return base.to_string(),
    };
    var(key).unwrap_or_else(|| fallback.to_string())
}

/// Resolve a credential id to a key + endpoint + protocol.
///
/// `claude_code` (reuse ~/.claude config) and `zwork_router` (the managed
/// gateway) are zWork's own; every other id is a models.dev provider id, so
/// anything opencode can talk to resolves here — key from Settings, else the
/// provider's env vars; endpoint from the per-model override, Settings, a
/// `<ID>_BASE_URL` env var, else the catalog.
pub fn resolve(credential: &str, settings: &settings::Settings, override_base_url: &str) -> Option<Credentials> {
    match credential {
        "claude_code" => resolve_claude_code(settings, override_base_url),
        "zwork_router" => resolve_router(settings, override_base_url),
        _ => resolve_catalog(credential, settings, override_base_url),
    }
}

fn resolve_claude_code(settings: &settings::Settings, override_base_url: &str) -> Option<Credentials> {
    if !settings.use_claude_code_config {
        return None;
    }
    let env = read_claude_code_env();
    // `sk-ant-oat…` is a Claude Pro/Max sign-in token, which Anthropic only
    // allows in its own apps (docs/research/subscription-signin-terms.md).
    let tok = env
        .get("ANTHROPIC_AUTH_TOKEN")
        .or_else(|| env.get("ANTHROPIC_API_KEY"))
        .filter(|t| !t.trim().is_empty() && !t.trim().starts_with("sk-ant-oat"))?;
    let (base, custom) = match (override_base_url.is_empty(), env.get("ANTHROPIC_BASE_URL")) {
        (false, _) => (override_base_url.to_string(), true),
        (true, Some(b)) if !b.is_empty() => (b.clone(), true),
        _ => ("https://api.anthropic.com".to_string(), false),
    };
    Some(Credentials {
        api_key: tok.clone(),
        base_url: base.trim_end_matches('/').to_string(),
        source: "claude_code".to_string(),
        provider: "anthropic".to_string(),
        api: Api::AnthropicMessages,
        custom_endpoint: custom,
    })
}

fn resolve_router(settings: &settings::Settings, override_base_url: &str) -> Option<Credentials> {
    const ROUTER: &str = "https://api.tryzwork.app/api";
    let saved = settings.api_keys.get("zwork_router").or_else(|| settings.api_keys.get("openai")).filter(|k| !k.trim().is_empty());
    let (key, source) = match saved {
        Some(k) => (k.clone(), "byok"),
        None => (std::env::var("ZWORK_GATEWAY_TOKEN").ok().filter(|t| !t.trim().is_empty())?, "env"),
    };
    let configured = || {
        settings.provider_config.get("zwork_router").and_then(|m| m.get("base_url")).filter(|b| !b.is_empty()).cloned()
    };
    let base = if !override_base_url.is_empty() {
        override_base_url.to_string()
    } else if source == "byok" {
        configured().unwrap_or_else(|| ROUTER.to_string())
    } else {
        ROUTER.to_string()
    };
    Some(Credentials {
        api_key: key,
        base_url: base.trim_end_matches('/').to_string(),
        source: source.to_string(),
        provider: "zwork_router".to_string(),
        api: Api::AnthropicMessages,
        custom_endpoint: true,
    })
}

fn resolve_catalog(credential: &str, settings: &settings::Settings, override_base_url: &str) -> Option<Credentials> {
    let catalog = catalog::global();
    let provider = catalog.provider(credential);
    let config = settings.provider_config.get(credential);
    let env_prefix = credential.to_uppercase().replace('-', "_");
    let nonempty = |v: Option<String>| v.filter(|s| !s.trim().is_empty());

    let saved_key = nonempty(settings.api_keys.get(credential).cloned())
        .or_else(|| crate::direct::catalog_key(credential));
    let env_key = provider
        .map(|p| p.env.clone())
        .unwrap_or_default()
        .into_iter()
        .chain([format!("{env_prefix}_API_KEY")])
        .find_map(|name| nonempty(std::env::var(name).ok()));
    let keyless = provider.map_or(false, |p| p.keyless);
    let (api_key, source) = match (saved_key, env_key) {
        (Some(k), _) => (k, "byok"),
        (None, Some(k)) => (k, "env"),
        // Local servers ignore auth, but the adapters refuse an empty key.
        (None, None) if keyless => ("local".to_string(), "local"),
        _ => return None,
    };

    let explicit_base = [
        Some(override_base_url.to_string()),
        config.and_then(|c| c.get("base_url").cloned()),
        std::env::var(format!("{env_prefix}_BASE_URL")).ok(),
    ]
    .into_iter()
    .find_map(nonempty);
    let custom_endpoint = explicit_base.is_some();
    let template = explicit_base.or_else(|| provider.map(|p| p.base_url.clone()))?;
    // `${AZURE_RESOURCE_NAME}`-style placeholders come from Settings or env.
    let base_url = catalog::interpolate(&template, |var| {
        config
            .and_then(|c| c.get(var).or_else(|| c.get(&var.to_lowercase())).cloned())
            .or_else(|| std::env::var(var).ok())
    });
    if base_url.is_empty() || base_url.contains("${") {
        return None;
    }
    let api = match provider.and_then(|p| p.api) {
        Some(api) => api,
        // Unknown id or unsupported auth: only usable through an explicit
        // OpenAI-compatible endpoint.
        None if custom_endpoint => Api::OpenAICompletions,
        None => return None,
    };
    Some(Credentials {
        api_key,
        base_url: base_url.trim_end_matches('/').to_string(),
        source: source.to_string(),
        provider: provider.map_or_else(|| credential.to_string(), |p| p.id.clone()),
        api,
        custom_endpoint,
    })
}

#[derive(Debug, Clone)]
pub struct Credentials {
    pub api_key: String,
    pub base_url: String,
    pub source: String,
    /// models.dev provider id (or zWork's own `zwork_router`).
    pub provider: String,
    /// The provider's default protocol; individual models may differ.
    pub api: Api,
    /// The endpoint was set by the user rather than taken from the catalog,
    /// so the model's declared protocol (shape) wins over the catalog's.
    pub custom_endpoint: bool,
}

pub async fn get_providers() -> impl IntoResponse {
    let s = settings::load();
    
    // 1. Credential status: the built-ins plus every provider a model uses.
    let mut credentials_status = serde_json::Map::new();
    let mut sources: Vec<String> = ["anthropic", "openai", "claude_code", "zwork_router"].map(String::from).to_vec();
    sources.extend(s.custom_models.iter().map(|m| m.credential.clone()));
    sources.extend(s.api_keys.iter().filter(|(_, v)| !v.is_empty()).map(|(k, _)| k.clone()));
    sources.sort();
    sources.dedup();
    for src in &sources {
        let cred = resolve(src, &s, "");
        credentials_status.insert(
            src.clone(),
            serde_json::json!({
                "configured": cred.is_some(),
                "source": cred.as_ref().map(|c| c.source.clone()),
                "base_url": cred.as_ref().map(|c| c.base_url.clone()),
                "api": cred.as_ref().map(|c| c.api.as_str()),
                "shape": if cred.as_ref().map_or(false, |c| c.api == Api::AnthropicMessages) { "anthropic" } else { "openai" },
            }),
        );
    }

    // 2. Build available models list
    // Custom models go first; synthesized claude_code entry goes last so it doesn't
    // hijack the default when the user has real provider models configured.
    let mut models = Vec::new();
    let mut synthesized_cc: Option<serde_json::Value> = None;

    let cc = resolve("claude_code", &s, "");
    if cc.is_some() {
        let existing = s.custom_models.iter().any(|m| m.credential == "claude_code");
        if !existing {
            let cc_model = read_claude_code_model().unwrap_or_default();
            let name = claude_code_name(&cc_model);
            synthesized_cc = Some(serde_json::json!({
                "id": "__claude_code__",
                "name": name,
                "subtitle": "Your Claude Code sign-in",
                "shape": "anthropic",
                "credential": "claude_code",
                "model_id": if cc_model.is_empty() { "(default)".to_string() } else { cc_model },
                "configured": true,
                "synthesized": true,
            }));
        }
    }

    for m in &s.custom_models {
        let cred = resolve(&m.credential, &s, &m.base_url_override);
        
        let subtitle = if m.credential == "zwork_router" {
            // Keyed on the lineup slot, not the upstream model it's pinned to.
            let blurb = match m.id.as_str() {
                "zwork-apex" => "Smartest",
                // Same words as the app's ModelPicker tag.
                "zwork-free" => "Doesn't use your allowance · may train on your data",
                id if id.starts_with("zwork-team-") => "Team only · for testing",
                _ => "Picks the right model for each task",
            };
            if cred.is_some() { blurb.to_string() } else { format!("{blurb} · sign in to zWork to use") }
        } else {
            let base = if !m.base_url_override.is_empty() {
                m.base_url_override.clone()
            } else {
                cred.as_ref().map(|c| c.base_url.clone()).unwrap_or_default()
            };
            
            let catalog = catalog::global();
            let label = match m.credential.as_str() {
                "claude_code" => "Local credentials".to_string(),
                other => catalog.provider(other).map_or_else(|| other.to_string(), |p| p.name.clone()),
            };

            if !base.is_empty() {
                format!("{} · {}", label, base)
            } else {
                label
            }
        };

        let name = saved_model_name(m);
        models.push(serde_json::json!({
            "id": m.id,
            "name": name,
            "subtitle": subtitle,
            "shape": m.shape,
            "credential": m.credential,
            "model_id": m.model_id,
            "base_url_override": m.base_url_override,
            "configured": cred.is_some(),
            "synthesized": false,
        }));
    }

    // Push synthesized claude_code entry last so it doesn't win the default slot
    if let Some(cc_entry) = synthesized_cc {
        models.push(cc_entry);
    }

    // Direct connections: tools the person already signed in to (T3 style).
    if crate::direct::claude_connected() {
        models.push(serde_json::json!({
            "id": crate::direct::CLAUDE_ID,
            "name": "Claude Code",
            "subtitle": "Claude plan on this computer",
            "shape": "anthropic",
            "credential": "direct_claude",
            "model_id": "claude",
            "configured": true,
            "synthesized": true,
        }));
    }
    if crate::direct::codex_connected() {
        models.push(serde_json::json!({
            "id": crate::direct::CODEX_ID,
            "name": "Codex",
            "subtitle": "ChatGPT plan on this computer",
            "shape": "openai",
            "credential": "direct_codex",
            "model_id": "codex",
            "configured": true,
            "synthesized": true,
        }));
    }
    if let Some(cred) = crate::direct::opencode_credential() {
        if resolve(cred, &s, "").is_some() {
            if let Some(provider) = catalog::global().provider(cred) {
                for m in &provider.models {
                    models.push(serde_json::json!({
                        "id": format!("{cred}:{}", m.id),
                        "name": m.name,
                        "subtitle": provider.name.clone(),
                        "shape": "openai",
                        "credential": cred,
                        "model_id": m.id,
                        "configured": true,
                        "synthesized": true,
                    }));
                }
            }
        }
    }

    for m in crate::chatgpt::models() {
        models.push(serde_json::json!({
            "id": format!("{}{}", crate::chatgpt::MODEL_PREFIX, m.slug),
            "name": m.name,
            "subtitle": "Your ChatGPT plan",
            "shape": "openai",
            "credential": crate::chatgpt::PROVIDER,
            "model_id": m.slug,
            "configured": true,
            "synthesized": true,
        }));
    }

    // Prefer: 1) saved default_model if valid, 2) first configured model, 3) first model overall
    let default_model = if !s.default_model.is_empty() && models.iter().any(|m| m.get("id").and_then(|v| v.as_str()) == Some(&s.default_model)) {
        s.default_model.clone()
    } else {
        // Pick the first *configured* non-synthesized model, else first overall
        models.iter()
            .find(|m| {
                m.get("configured").and_then(|v| v.as_bool()).unwrap_or(false)
                    && !m.get("synthesized").and_then(|v| v.as_bool()).unwrap_or(false)
            })
            .or_else(|| models.first())
            .and_then(|m| m.get("id").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string()
    };

    Json(serde_json::json!({
        "credentials": credentials_status,
        "models": models,
        "default_model": default_model,
        "direct": crate::direct::status(),
    }))
}


/// Every provider zWork can talk to (models.dev + local), without models.
/// `GET /api/providers/catalog`
pub async fn get_provider_catalog() -> impl IntoResponse {
    let s = settings::load();
    let catalog = catalog::global();
    let providers: Vec<Value> = catalog
        .providers()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "supported": p.supported(),
                "api": p.api.map(|a| a.as_str()),
                "base_url": p.base_url,
                "env": p.env,
                "vars": p.vars,
                "doc": p.doc,
                "keyless": p.keyless,
                "model_count": p.models.len(),
                "configured": p.supported() && resolve(&p.id, &s, "").is_some(),
            })
        })
        .collect();
    Json(json!({ "providers": providers }))
}

/// One provider's models with limits, pricing and capabilities.
/// `GET /api/providers/catalog/:id`
pub async fn get_provider_catalog_models(Path(id): Path<String>) -> impl IntoResponse {
    let catalog = catalog::global();
    match catalog.provider(&id) {
        Some(p) => Json(json!({ "id": p.id, "name": p.name, "models": p.models })).into_response(),
        None => (axum::http::StatusCode::NOT_FOUND, Json(json!({ "error": "unknown provider" }))).into_response(),
    }
}

pub async fn get_settings() -> impl IntoResponse {
    let s = settings::load();
    Json(settings::public_view(&s))
}

/// Accepts a **partial** settings patch and merges it into the existing persisted settings.
/// Sending only `{ "api_keys": { "zwork_router": "tok" } }` will NOT wipe other fields.
#[derive(serde::Deserialize, Default)]
pub struct SettingsPatch {
    pub api_keys: Option<std::collections::HashMap<String, String>>,
    pub provider_config: Option<std::collections::HashMap<String, std::collections::HashMap<String, String>>>,
    pub default_model: Option<String>,
    /// Replaces the whole backup list.
    pub backup_models: Option<Vec<String>>,
    pub use_claude_code_config: Option<bool>,
    pub telemetry_enabled: Option<bool>,
    pub error_reports_enabled: Option<bool>,
    pub learn_from_runs: Option<bool>,
    /// Settings → Memory: remember between chats.
    pub memory_enabled: Option<bool>,
    pub privacy_mask: Option<bool>,
    pub telegram_chat_id: Option<String>,
    /// Synced from the cloud session (`CloudUser.tier`) by the desktop app.
    /// The sidecar uses it to enforce the free-tier scheduled-task cap.
    pub account_tier: Option<String>,
    /// Settings → Profile. Replaces the whole profile.
    pub profile: Option<settings::Profile>,
    /// Settings → Usage. 0 turns the limit off.
    pub monthly_limit_usd: Option<f64>,
}

pub async fn put_settings(Json(patch): Json<SettingsPatch>) -> impl IntoResponse {
    let mut s = settings::load();

    // Merge api_keys: only update keys that are explicitly provided
    if let Some(keys) = patch.api_keys {
        for (k, v) in keys {
            s.api_keys.insert(k, v);
        }
    }

    // Merge provider_config: deep merge — update only the sub-maps provided
    if let Some(pc) = patch.provider_config {
        for (provider, cfg) in pc {
            let entry = s.provider_config.entry(provider).or_default();
            for (k, v) in cfg {
                entry.insert(k, v);
            }
        }
    }

    if let Some(dm) = patch.default_model {
        s.default_model = dm;
    }
    if let Some(list) = patch.backup_models {
        s.backup_models = crate::harness::fallback::clean_list(list);
    }
    if let Some(ucc) = patch.use_claude_code_config {
        s.use_claude_code_config = ucc;
    }
    if let Some(te) = patch.telemetry_enabled {
        s.telemetry_enabled = te;
    }
    if let Some(on) = patch.error_reports_enabled {
        s.error_reports_enabled = on;
    }
    if let Some(on) = patch.learn_from_runs {
        s.learn_from_runs = on;
    }
    if let Some(on) = patch.memory_enabled {
        s.memory_off = !on;
    }
    if let Some(on) = patch.privacy_mask {
        s.privacy_mask = on;
    }
    if let Some(chat_id) = patch.telegram_chat_id {
        s.telegram_chat_id = chat_id;
    }
    if let Some(tier) = patch.account_tier {
        // Normalize: accept cloud-tier values, default anything odd to "free".
        let t = tier.to_ascii_lowercase();
        s.account_tier = match t.as_str() {
            "pro" | "max" => t,
            _ => "free".to_string(),
        };
    }

    if let Some(profile) = patch.profile {
        s.profile = profile.clamp();
    }
    if let Some(limit) = patch.monthly_limit_usd {
        s.monthly_limit_usd = if limit.is_finite() { limit.clamp(0.0, 1_000_000.0) } else { 0.0 };
    }

    settings::save(&mut s);
    Json(settings::public_view(&s))
}

// SettingsPublic mirrors the public view of settings (API keys masked)
#[derive(Serialize)]
pub struct SettingsPublic {
    pub default_model: String,
    pub use_claude_code_config: bool,
    pub telemetry_enabled: bool,
    pub error_reports_enabled: bool,
    pub learn_from_runs: bool,
    pub privacy_mask: bool,
    pub api_keys: HashMap<String, String>,
    pub provider_config: HashMap<String, HashMap<String, String>>,
    pub custom_models: Vec<settings::CustomModel>,
    pub backup_models: Vec<String>,
    pub telegram_chat_id: String,
    pub account_tier: String,
    pub profile: settings::Profile,
    pub monthly_limit_usd: f64,
    /// The name zWork calls the user right now (profile, onboarding, or OS user).
    pub display_name: String,
    /// Remember between chats (Settings → Memory). Off: nothing is read or saved.
    pub memory_enabled: bool,
}

/// Settings → Privacy: where zWork keeps what it learned, and how many notes.
pub async fn lessons_status() -> impl IntoResponse {
    Json(json!({ "path": crate::lessons::path(), "count": crate::lessons::count() }))
}

pub async fn lessons_clear() -> impl IntoResponse {
    match crate::lessons::clear() {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

pub async fn list_chats() -> impl IntoResponse {
    // Previews come from the files; bring replies being streamed up to date.
    crate::agent::harness_turn::save_all_live_replies().await;
    let list = chatstore::list_all();
    Json(serde_json::json!({ "chats": list }))
}

pub async fn create_chat(Json(req): Json<CreateChatRequest>) -> axum::response::Response {
    use axum::http::StatusCode;
    let model = req.model.unwrap_or_default();
    let project_id = req.project_id.unwrap_or_default();

    // A group chat: only members who exist, each once, at most four.
    let mut members: Vec<crate::crewstore::CrewMember> = Vec::new();
    for id in &req.crew_ids {
        if let Some(m) = crate::crewstore::get(id) {
            if !members.iter().any(|x| x.id == m.id) {
                members.push(m);
            }
        }
    }
    if !req.crew_ids.is_empty() && (members.is_empty() || members.len() > crate::crewgroup::MAX_MEMBERS) {
        let error = if members.is_empty() {
            "Pick at least one member for the group chat.".to_string()
        } else {
            format!("A group chat holds up to {} members. Take some out and try again.", crate::crewgroup::MAX_MEMBERS)
        };
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response();
    }
    let default_title = if members.is_empty() {
        "New chat".to_string()
    } else {
        members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")
    };
    let title = req.title.unwrap_or(default_title);

    let mut chat = chatstore::create(&title, &model, &project_id);
    chat.crew_id = req.crew_id.unwrap_or_default();
    chat.crew_ids = members.iter().map(|m| m.id.clone()).collect();
    if let Some(first) = members.first() {
        chat.crew_id = first.id.clone();
    }
    chatstore::save(&chat);
    Json(chat).into_response()
}

#[derive(Deserialize, Default)]
pub struct GetChatQuery {
    /// Only messages from this index on (a group chat's poll already has the rest).
    from: Option<usize>,
}

pub async fn get_chat(Path(chat_id): Path<String>, Query(q): Query<GetChatQuery>) -> impl IntoResponse {
    // Read before the chat: a member no longer marked as replying has already saved their last words.
    let replying = crate::crewgroup::replying(&chat_id);
    // Streamed text is saved in batches. Opening a chat mid-reply resumes the
    // live stream from now, so the file must already hold everything before it.
    let live = crate::agent::harness_turn::save_live_reply(&chat_id).await;
    // For a reply being streamed, the file is the one read under the save's lock.
    let chat = match &live {
        Some(live) if live.chat.is_some() => live.chat.clone(),
        _ => chatstore::get(&chat_id),
    };
    match chat {
        Some(mut chat) => {
            // Past the end means messages were removed: send them all so the app starts over.
            let from = q.from.filter(|&f| f <= chat.messages.len()).unwrap_or(0);
            let count = chat.messages.len();
            chat.messages.drain(..from);
            let mut body = json!(chat);
            body["from"] = json!(from);
            body["count"] = json!(count);
            // Lets the app tell a reply still being written apart from one
            // that ended without any text (a failed run).
            body["running"] = json!(crate::agent::run_state::live_run(&chat_id).is_some());
            // Group chat: which members are replying now (the app shows it and keeps asking).
            // ...and after it, in case a member started in between (the union only makes the app ask for more).
            let mut replying = replying;
            for m in crate::crewgroup::replying(&chat_id) {
                if !replying.contains(&m) { replying.push(m); }
            }
            body["replying"] = json!(replying);
            body["group_busy"] = json!(crate::crewgroup::busy(&chat_id));
            // Where in the live stream the saved text ends (-1: before the first
            // event): the app follows the run after that, so no piece is lost or shown twice.
            if let Some(live) = &live {
                body["live_after"] = json!(live.applied.map_or(-1, |s| s as i64));
            }
            Json(body)
        }
        None => Json(json!({ "error": "Chat not found" })),
    }
}

/// Settings → Usage: this month's spend, by day and by chat, with the limit.
pub async fn usage_month() -> impl IntoResponse {
    // Replies being written right now carry their latest cost into the files first.
    crate::agent::harness_turn::save_all_live_replies().await;
    let s = settings::load();
    let mut body = json!(crate::spend::this_month(&s));
    body["limit"] = json!(s.monthly_limit_usd);
    Json(body)
}

/// Token/cost usage for one chat: cumulative totals plus a per-message
/// breakdown (assistant rows only). Covers BYOK / claude_code / Ollama turns
/// that cloud analytics never see.
pub async fn chat_usage(Path(chat_id): Path<String>) -> impl IntoResponse {
    match chatstore::get(&chat_id) {
        Some(chat) => Json(json!({
            "chat_id": chat.id,
            "totals": chat.usage_totals,
            "messages": chat
                .messages
                .iter()
                .filter(|m| m.role == "assistant")
                .filter_map(|m| m.usage.as_ref().map(|u| json!({ "message_id": m.id, "usage": u })))
                .collect::<Vec<_>>(),
        })),
        None => Json(json!({ "error": "Chat not found" })),
    }
}

pub async fn patch_chat(
    Path(chat_id): Path<String>,
    Json(req): Json<PatchChatRequest>,
) -> impl IntoResponse {
    let shared = crate::rooms::is_shared(&chat_id);
    let mut renamed = None;
    let chat = {
        let _lock = chatstore::chat_lock();
        let mut chat = match chatstore::get(&chat_id) {
            Some(c) => c,
            None => return Json(json!({ "error": "Chat not found" })),
        };

        if let Some(ref title) = req.title {
            if *title != chat.title && !title.trim().is_empty() && (shared || !chat.crew_ids.is_empty()) {
                renamed = Some(title.trim().to_string());
            }
            chat.title = title.clone();
        }
        if let Some(ref proj) = req.project_id {
            chat.project_id = proj.clone();
        }
        if let Some(crew_id) = req.crew_id {
            chat.crew_id = crew_id;
        }

        chatstore::save(&chat);
        chat
    };
    // A group's new name is a line in its thread, and reaches the people in it.
    if let Some(title) = renamed {
        let ev = crate::rooms::Event::new("renamed", &title);
        if let Some(row) = chatstore::append_message(&chat_id, "system", json!(crate::rooms::event_line("You", &ev, ""))) {
            if shared {
                tokio::spawn(crate::rooms::announce(chat_id.clone(), row.id, ev));
            }
        }
        return Json(json!(chatstore::get(&chat_id).unwrap_or(chat)));
    }
    Json(json!(chat))
}

pub async fn delete_chat(Path(chat_id): Path<String>) -> impl IntoResponse {
    let ok = chatstore::delete(&chat_id);
    crate::crewgroup::forget(&chat_id);
    crate::motes::stop_party_talk(&chat_id);
    Json(json!({ "success": ok }))
}

pub async fn patch_message(
    Path((chat_id, message_id)): Path<(String, String)>,
    Json(req): Json<PatchMessageRequest>,
) -> impl IntoResponse {
    let updated = chatstore::update_message(&chat_id, &message_id, req.content, req.activities);
    Json(json!({ "success": updated.is_some(), "message": updated }))
}

/// Save every reply still being streamed. The app calls this right before it
/// stops the backend on quit, which gives no chance to save afterwards.
pub async fn save_live_replies() -> impl IntoResponse {
    crate::agent::harness_turn::save_all_live_replies().await;
    crate::direct::stop_all().await;
    crate::harness::tools::background::kill_all();
    Json(json!({ "success": true }))
}

pub async fn stop_chat(Path(chat_id): Path<String>) -> impl IntoResponse {
    // A group chat's reply that was stopped hands nothing over; the messages waiting their turn stay.
    crate::crewgroup::note_stop(&chat_id);
    crate::motes::stop_party_talk(&chat_id);
    // Durable abort first so the open operation reconciles as cancelled
    // (never auto-resumes) even when the task is killed before it settles.
    // Unconsumed steer/follow-up messages come back for the composer.
    let stop = crate::agent::run_state::request_stop(&chat_id).await;
    // The turn task is aborted next and won't save again: keep the text
    // streamed since the last batched save.
    crate::agent::harness_turn::save_live_reply(&chat_id).await;
    let stopped = crate::watchdog::cancel_run(&chat_id);
    Json(json!({
        "success": stopped || stop.requested,
        "steer": stop.steer,
        "follow_up": stop.follow_up,
    }))
}

pub async fn approve_gate(Path((_chat_id, gate_id)): Path<(String, String)>) -> impl IntoResponse {
    let ok = crate::agent::approve_gate(&gate_id);
    Json(json!({ "success": ok }))
}

pub async fn reject_gate(Path((_chat_id, gate_id)): Path<(String, String)>) -> impl IntoResponse {
    let ok = crate::agent::reject_gate(&gate_id);
    Json(json!({ "success": ok }))
}

/// Unanswered permission gates for a chat, for polling after a stream
/// drop (the gate card lives on the SSE stream; without this a
/// disconnected UI silently eats the 10-minute auto-deny).
pub async fn list_chat_gates(Path(chat_id): Path<String>) -> impl IntoResponse {
    Json(json!({ "gates": crate::agent::run_state::chat_gates(&chat_id) }))
}

#[derive(Deserialize, Debug)]
pub struct QueueMessageRequest {
    pub message: String,
}

fn queue_outcome_json<T: serde::Serialize>(outcome: crate::agent::run_state::QueueOutcome<T>) -> Json<Value> {
    use crate::agent::run_state::QueueOutcome;
    match outcome {
        QueueOutcome::Done(value) => Json(json!({ "queued": true, "result": value })),
        QueueOutcome::NotBusy => Json(json!({ "queued": false, "reason": "not-busy" })),
        QueueOutcome::Failed(error) => Json(json!({ "queued": false, "reason": "error", "error": error })),
    }
}

/// A group chat's messages each get their own turn, speaker choice and cap check, so none may join a live reply.
fn group_no_queue(chat_id: &str) -> Option<Json<Value>> {
    chatstore::get(chat_id).filter(|c| !c.crew_ids.is_empty()).map(|_| {
        Json(json!({ "queued": false, "reason": "error", "error": "Messages in a group chat wait their turn on their own. Send it as a normal message." }))
    })
}

/// Steer the live run (message joins the current operation at its next
/// checkpoint).
pub async fn steer_chat(Path(chat_id): Path<String>, Json(req): Json<QueueMessageRequest>) -> impl IntoResponse {
    if let Some(no) = group_no_queue(&chat_id) { return no; }
    queue_outcome_json(crate::agent::run_state::steer(&chat_id, &req.message).await)
}

/// Queue a follow-up message for when the live run finishes.
pub async fn follow_up_chat(Path(chat_id): Path<String>, Json(req): Json<QueueMessageRequest>) -> impl IntoResponse {
    if let Some(no) = group_no_queue(&chat_id) { return no; }
    queue_outcome_json(crate::agent::run_state::queue_follow_up(&chat_id, &req.message).await)
}

/// Queue a whole next run.
pub async fn next_run_chat(Path(chat_id): Path<String>, Json(req): Json<QueueMessageRequest>) -> impl IntoResponse {
    if let Some(no) = group_no_queue(&chat_id) { return no; }
    queue_outcome_json(crate::agent::run_state::queue_next_run(&chat_id, &req.message).await)
}

/// Snapshot the live run's queued items.
pub async fn list_chat_queue(Path(chat_id): Path<String>) -> impl IntoResponse {
    match crate::agent::run_state::queued(&chat_id).await {
        crate::agent::run_state::QueueOutcome::Done(items) => Json(json!({ "live": true, "items": items })),
        _ => Json(json!({ "live": false, "items": [] })),
    }
}

/// Cancel one queued item; "cancelled"/"not_found" mean the composer
/// should restore the message, "consumed" means the run already took it.
pub async fn cancel_chat_queue(Path((chat_id, entry_id)): Path<(String, String)>) -> impl IntoResponse {
    queue_outcome_json(crate::agent::run_state::cancel_queued(&chat_id, &entry_id).await)
}

#[derive(Deserialize, Debug)]
pub struct QueueModeRequest {
    pub steering: Option<String>,
    #[serde(rename = "followUp")]
    pub follow_up: Option<String>,
}

/// Set steering / follow-up queue modes ("all" | "one-at-a-time").
pub async fn put_chat_queue_mode(Path(chat_id): Path<String>, Json(req): Json<QueueModeRequest>) -> impl IntoResponse {
    queue_outcome_json(crate::agent::run_state::set_queue_modes(
        &chat_id,
        req.steering.as_deref(),
        req.follow_up.as_deref(),
    ))
}

/// Re-attach to a live run's event stream: replays from `?after=<cursor>`
/// (the last seq the client saw) then streams live until the run ends.
/// Without a live run, emits one `run_state { live: false }` event.
pub async fn chat_run_live(
    Path(chat_id): Path<String>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    // `after=<seq>`: the events after seq; `after=-1`: every retained event; none: from now.
    let replay = params.get("after").and_then(|v| v.parse::<i64>().ok()).map(|n| u64::try_from(n).ok());
    let stream = crate::agent::run_state::attach_or_idle_replay(&chat_id, replay);
    let stream = crate::agent::run_state::with_gates(chat_id, stream);
    let mapped = stream.map(|val| {
        let s = serde_json::to_string(&val).unwrap_or_default();
        Ok::<Event, Infallible>(Event::default().data(s))
    });
    Sse::new(mapped).keep_alive(axum::response::sse::KeepAlive::default())
}

/// The settings a group chat's queued turns run with, from the latest send.
fn group_ctx(req: &ChatStreamRequest) -> crate::crewgroup::SendCtx {
    crate::crewgroup::SendCtx {
        model_id: req.model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| {
            let saved = crate::settings::load().default_model;
            if saved.is_empty() { "deepseek-flash".to_string() } else { saved }
        }),
        project_id: req.project_id.clone().unwrap_or_default(),
        plan_mode: req.plan_mode,
        auto_approve: req.auto_approve_destructive,
        artifact_mode: req.artifact_mode,
        web_search: req.web_search_enabled,
        effort: req.effort.clone().filter(|e| valid_effort(e)),
    }
}

/// Effort ids the prompt bar can send.
fn valid_effort(effort: &str) -> bool {
    matches!(effort, "low" | "medium" | "high" | "xhigh" | "max")
}

/// What is wrong with a group message, in plain words.
fn group_text_error(text: &str) -> Option<&'static str> {
    if text.trim().is_empty() {
        Some("Type a message to send.")
    } else if text.chars().count() > 20_000 {
        Some("That message is too long to send in a group chat. Shorten it and try again.")
    } else {
        None
    }
}

/// Send a message in a group chat. Never waits: the row is saved and an answer is queued.
pub async fn group_send(Path(chat_id): Path<String>, Json(req): Json<ChatStreamRequest>) -> impl IntoResponse {
    // Regenerate: answer a message already in the chat, without adding it again.
    if let Some(row_id) = &req.answer_row {
        return match crate::crewgroup::answer(&chat_id, row_id, group_ctx(&req)) {
            Some(row) => Json(json!({ "message": row })),
            None => Json(json!({ "error": "That message isn't in this group chat." })),
        };
    }
    if let Some(error) = group_text_error(&req.message) {
        return Json(json!({ "error": error }));
    }
    if !req.attachments.is_empty() {
        return Json(json!({ "error": "Files can't be shared in a group chat yet." }));
    }
    if chatstore::get(&chat_id).filter(|c| !c.crew_ids.is_empty()).is_none() {
        return Json(json!({ "error": "This isn't a group chat." }));
    }
    match crate::crewgroup::send(&chat_id, &req.message, group_ctx(&req)) {
        Some(row) => Json(json!({ "message": row })),
        None => Json(json!({ "error": "Chat not found" })),
    }
}

/// Stop a whole group chat: the reply being written ends, and nobody still waiting starts.
pub async fn stop_group(Path(chat_id): Path<String>) -> impl IntoResponse {
    crate::crewgroup::drop_waiting(&chat_id);
    stop_chat(Path(chat_id)).await
}

#[derive(Deserialize)]
pub struct AddMemberRequest {
    pub crew_id: String,
}

/// Add a crew member to a group chat.
pub async fn add_group_member(Path(chat_id): Path<String>, Json(req): Json<AddMemberRequest>) -> impl IntoResponse {
    match crate::crewgroup::add_member(&chat_id, &req.crew_id) {
        Ok(chat) => Json(json!(chat)),
        Err(error) => Json(json!({ "error": error })),
    }
}

/// Take a member out of a group chat.
pub async fn remove_group_member(Path((chat_id, crew_id)): Path<(String, String)>) -> impl IntoResponse {
    match crate::crewgroup::remove_member(&chat_id, &crew_id) {
        Ok(chat) => Json(json!(chat)),
        Err(error) => Json(json!({ "error": error })),
    }
}

/// Members explicitly pinged with `@Name` in a user message. `None` means the
/// message wasn't directed at anyone in particular (no @mention, or `@all`).
/// A directed ping gets no autonomous hand-offs: only those motes answer.
fn party_directed_targets(members: &[Value], message: &str) -> Option<Vec<Value>> {
    let lower = message.to_lowercase();
    if lower.contains("@all") || lower.contains("@everyone") {
        return None;
    }
    let mut named_any = false;
    let mut mentioned: Vec<Value> = Vec::new();
    for m in members {
        let Some(name) = m.get("name").and_then(Value::as_str) else { continue };
        let n = name.trim().to_lowercase();
        if n.is_empty() {
            continue;
        }
        let hit = lower.contains(&format!("@{n}")) || lower.contains(&format!("@{}", n.replace(' ', "")));
        if hit {
            named_any = true;
            if !m.get("paused").and_then(Value::as_bool).unwrap_or(false) {
                mentioned.push(m.clone());
            }
        }
    }
    named_any.then_some(mentioned)
}

fn party_is_broadcast(message: &str) -> bool {
    let lower = message.to_lowercase();
    lower.contains("@all") || lower.contains("@everyone")
}

/// How well a member's focus/instructions (its "skill set") matches the message.
fn party_fit_score(member: &Value, message_lower: &str, msg_words: &[String]) -> i32 {
    let name = member.get("name").and_then(Value::as_str).unwrap_or("").trim().to_lowercase();
    let mut score = 0;
    // Calling a mote by name in plain text counts as asking them.
    if !name.is_empty() && message_lower.contains(&name) {
        score += 6;
    }
    let focus = member.get("instructions").and_then(Value::as_str).unwrap_or("").to_lowercase();
    if focus.is_empty() {
        return score;
    }
    let prof: std::collections::HashSet<&str> = focus
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .collect();
    for w in msg_words {
        if prof.contains(w.as_str()) {
            score += 4;
        } else if w.len() >= 5 && focus.contains(w.as_str()) {
            score += 2;
        }
    }
    score
}

/// The single awake member best suited to answer an undirected party message:
/// highest focus/skill overlap with `message`; ties (and no overlap at all)
/// resolve by rotating to the member after `last_speaker`.
fn party_best_responder(members: &[Value], message: &str, last_speaker: Option<&str>) -> Option<Value> {
    let n = members.len();
    if n == 0 {
        return None;
    }
    let message_lower = message.to_lowercase();
    let msg_words: Vec<String> = message_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_string)
        .collect();
    let start = last_speaker
        .and_then(|ls| members.iter().position(|m| m.get("id").and_then(Value::as_str) == Some(ls)))
        .map(|i| i + 1)
        .unwrap_or(0);
    let mut best: Option<(i32, Value)> = None;
    for step in 0..n {
        let m = &members[(start + step) % n];
        if m.get("paused").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let score = party_fit_score(m, &message_lower, &msg_words);
        if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            best = Some((score, m.clone()));
        }
    }
    best.map(|(_, m)| m)
}

/// Who should answer a user message in a party, and whether motes may hand the
/// turn to each other on their own afterwards:
/// - `@Name` ping(s): only those motes, no hand-offs;
/// - `@all` / `@everyone`: every awake member, hand-offs allowed;
/// - otherwise: the single best-fit awake member for the message, who may
///   @mention the others to bring them in.
fn party_responders(members: &[Value], message: &str, last_speaker: Option<&str>) -> (Vec<Value>, bool) {
    if party_is_broadcast(message) {
        let all = members
            .iter()
            .filter(|m| !m.get("paused").and_then(Value::as_bool).unwrap_or(false))
            .cloned()
            .collect();
        return (all, true);
    }
    if let Some(targets) = party_directed_targets(members, message) {
        return (targets, false);
    }
    let one = party_best_responder(members, message, last_speaker).into_iter().collect();
    (one, true)
}

/// Other awake party members mentioned in `text` (by @Name or, for names of 4+
/// characters, their plain name), in the order they appear. Lets motes hand
/// the conversation to each other on their own.
fn party_mentions_in(text: &str, members: &[Value], speaker_id: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let awake_other = |m: &Value| {
        m.get("id").and_then(Value::as_str).is_some_and(|id| id != speaker_id)
            && !m.get("paused").and_then(Value::as_bool).unwrap_or(false)
    };
    if lower.contains("@all") || lower.contains("@everyone") {
        return members
            .iter()
            .filter(|m| awake_other(m))
            .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
    }
    let mut hits: Vec<(usize, String)> = Vec::new();
    for m in members {
        if !awake_other(m) {
            continue;
        }
        let Some(id) = m.get("id").and_then(Value::as_str) else { continue };
        let Some(name) = m.get("name").and_then(Value::as_str) else { continue };
        let n = name.trim().to_lowercase();
        if n.is_empty() {
            continue;
        }
        let mut pos: Option<usize> = None;
        for pat in [format!("@{n}"), format!("@{}", n.replace(' ', ""))] {
            if let Some(p) = lower.find(&pat) {
                pos = Some(pos.map_or(p, |old| old.min(p)));
            }
        }
        if pos.is_none() && n.chars().count() >= 4 {
            let mut from = 0usize;
            while let Some(rel) = lower[from..].find(&n) {
                let start = from + rel;
                let end = start + n.len();
                let before_ok = lower[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric());
                let after_ok = lower[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric());
                if before_ok && after_ok {
                    pos = Some(start);
                    break;
                }
                from = end;
            }
        }
        if let Some(p) = pos {
            hits.push((p, id.to_string()));
        }
    }
    hits.sort_by_key(|(p, _)| *p);
    hits.into_iter().map(|(_, id)| id).collect()
}

// SSE Chat Stream Endpoint
pub async fn chat_stream_route(
    Json(req): Json<ChatStreamRequest>,
) -> axum::response::Response {
    // A group chat: the message is a row at once and an answer is queued (see crewgroup).
    if let Some(chat) = req.chat_id.as_deref().and_then(chatstore::get).filter(|c| !c.crew_ids.is_empty()) {
        let wire = |val: Value| Ok::<Event, Infallible>(Event::default().data(serde_json::to_string(&val).unwrap_or_default()));
        let error = group_text_error(&req.message).or(if req.attachments.is_empty() { None } else { Some("Files can't be shared in a group chat yet.") });
        if error.is_none() {
            crate::crewgroup::send(&chat.id, &req.message, group_ctx(&req));
        }
        let mut events = vec![json!({ "type": "chat", "id": chat.id, "title": chat.title })];
        events.extend(error.map(|e| json!({ "type": "error", "text": e })));
        events.push(json!({ "type": "end" }));
        return Sse::new(futures_util::stream::iter(events).map(wire)).into_response();
    }

    // One run per chat: a message for a chat whose run is still going (a second
    // window, a send racing a reload) joins that run instead of starting a
    // parallel run on the same history. It goes in as a steer, so the agent
    // reads it at its next step: a question mid-task gets answered then, not
    // after the whole task. The client then keeps watching the run.
    // shortcut: attachments still start a new run (the queue carries text only); queue them too if that bites.
    if let (Some(existing), true) = (req.chat_id.as_deref(), req.attachments.is_empty()) {
        let wire = |val: Value| Ok::<Event, Infallible>(Event::default().data(serde_json::to_string(&val).unwrap_or_default()));
        let mut outcome = crate::agent::run_state::steer(existing, &req.message).await;
        // Another message for this chat is starting its run right now: wait
        // for that run to register, then join it.
        while matches!(outcome, crate::agent::run_state::QueueOutcome::NotBusy) && !crate::agent::run_state::claim_start(existing) {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            outcome = crate::agent::run_state::steer(existing, &req.message).await;
        }
        match outcome {
            crate::agent::run_state::QueueOutcome::NotBusy => {}
            crate::agent::run_state::QueueOutcome::Done(entry_id) => {
                let head = futures_util::stream::iter(vec![json!({ "type": "queued", "entry_id": entry_id })]);
                let live = crate::agent::run_state::attach_or_idle(existing, None);
                return Sse::new(head.chain(live).map(wire))
                    .keep_alive(axum::response::sse::KeepAlive::default())
                    .into_response();
            }
            crate::agent::run_state::QueueOutcome::Failed(error) => {
                let events = vec![
                    json!({ "type": "error", "text": format!("zWork is still working on this chat and couldn't queue your message: {error}") }),
                    json!({ "type": "end" }),
                ];
                return Sse::new(futures_util::stream::iter(events).map(wire)).into_response();
            }
        }
    }

    // The Chrome side panel sends no model: it gets the one picked in Settings.
    let model_id = req.model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| {
        let saved = crate::settings::load().default_model;
        if saved.is_empty() { "deepseek-flash".to_string() } else { saved }
    });

    // Settings → Usage: a run billed to the user's own keys stops at their monthly limit,
    // before a new chat is even made. At 80% it goes ahead with a heads-up.
    let mut heads: Vec<Value> = Vec::new();
    match crate::spend::check(&model_id) {
        crate::spend::Gate::Go => {}
        crate::spend::Gate::Warn(text) => heads.push(json!({ "type": "spend_warning", "text": text })),
        crate::spend::Gate::Stop(text) => {
            if let Some(id) = req.chat_id.as_deref() {
                crate::agent::run_state::release_start(id);
            }
            let wire = |val: Value| Ok::<Event, Infallible>(Event::default().data(serde_json::to_string(&val).unwrap_or_default()));
            let events = vec![json!({ "type": "spend_limit", "text": text }), json!({ "type": "end" })];
            return Sse::new(futures_util::stream::iter(events).map(wire)).into_response();
        }
    }

    let chat_id = req.chat_id.unwrap_or_else(|| {
        let title = req.new_chat_title.as_deref().unwrap_or("New chat");
        let mut chat = chatstore::create(
            title,
            &req.model.clone().unwrap_or_default(),
            &req.project_id.clone().unwrap_or_default(),
        );
        chat.crew_id = req.crew_id.clone().unwrap_or_default();
        chatstore::save(&chat);
        chat.id
    });

    let project_id = req.project_id.unwrap_or_default();

    // Mote party: a group chat where several motes reply one after another in
    // the same thread. Orchestrated here over one SSE stream, with each reply
    // tagged by a `mote_speaker` event so the UI can show who is talking.
    if let Some(party_id) = req
        .mote_party_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    {
        let wire = |val: Value| Ok::<Event, Infallible>(Event::default().data(serde_json::to_string(&val).unwrap_or_default()));
        let Some(party) = crate::motes::party(&party_id) else {
            let events = vec![json!({ "type": "error", "text": "This party no longer exists." }), json!({ "type": "end" })];
            return Sse::new(futures_util::stream::iter(events).map(wire)).into_response();
        };
        let model_id = req.model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| {
            let saved = crate::settings::load().default_model;
            if saved.is_empty() { "deepseek-flash".to_string() } else { saved }
        });
        if let crate::spend::Gate::Stop(text) = crate::spend::check(&model_id) {
            let events = vec![json!({ "type": "error", "text": text }), json!({ "type": "end" })];
            return Sse::new(futures_util::stream::iter(events).map(wire)).into_response();
        }
        crate::motes::note_party_message(&party_id, &chat_id, &req.message);
        let title = crate::chatstore::get(&chat_id).map(|c| c.title).unwrap_or_else(|| "Party".to_string());
        let members = crate::motes::party_member_motes(&party_id);
        // Undirected messages go to the single best-fit member (rotating on
        // ties/no match); a ping is 1:1; @all wakes everyone awake.
        let last_speaker = crate::chatstore::get(&chat_id).and_then(|c| {
            c.messages
                .iter()
                .rev()
                .find(|m| m.role == "assistant" && !m.speaker.is_empty())
                .map(|m| m.speaker.clone())
        });
        let (responders, allow_handoffs) =
            party_responders(&members, &req.message, last_speaker.as_deref());
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(128);
        let _ = tx
            .send(Ok(Event::default().data(
                json!({ "type": "chat", "id": chat_id, "title": title }).to_string(),
            )))
            .await;
        if responders.is_empty() {
            let _ = tx
                .send(Ok(Event::default().data(
                    json!({ "type": "error", "text": "No one in this party can reply right now. Resume a paused mote and try again." }).to_string(),
                )))
                .await;
            let _ = tx
                .send(Ok(Event::default().data(json!({ "type": "end" }).to_string())))
                .await;
            return Sse::new(tokio_stream::wrappers::ReceiverStream::new(rx)).into_response();
        }
        // The user's row goes in once; the members' turns answer it without adding more.
        let user_row_id = crate::chatstore::append_message(&chat_id, "user", json!(req.message))
            .map(|m| m.id)
            .unwrap_or_default();
        let ctx_project = project_id.clone();
        let plan_mode = req.plan_mode;
        let auto_approve = req.auto_approve_destructive;
        let web_search = req.web_search_enabled;
        let effort = req.effort.clone();
        let message = req.message.clone();
        let talk = crate::motes::begin_party_talk(&chat_id);
        tokio::spawn(async move {
            use futures_util::StreamExt;
            use std::collections::VecDeque;
            // Initial replies: everyone asked, each once, in order. After that a
            // mote may hand the conversation to another member by @mentioning
            // them; those hand-offs keep going for a few turns so the motes can
            // actually talk to each other without the user prompting every line.
            const MAX_PARTY_TURNS: usize = 6;
            let mut queue: VecDeque<(Value, Option<String>)> =
                responders.iter().cloned().map(|m| (m, None)).collect();
            let mut turns = 0usize;
            while let Some((m, handed_from)) = queue.pop_front() {
                // Stop, a newer message or deleting the chat ends the exchange here.
                // Not a lost connection: the app reconnects to the chat by itself.
                if turns >= MAX_PARTY_TURNS || !crate::motes::party_talk_goes_on(&chat_id, &talk) {
                    break;
                }
                if turns > 0 {
                    if let crate::spend::Gate::Stop(text) = crate::spend::check(&model_id) {
                        let _ = tx.send(Ok(Event::default().data(json!({ "type": "error", "text": text }).to_string()))).await;
                        break;
                    }
                }
                let mid = m.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                if mid.is_empty() {
                    continue;
                }
                let mname = m.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
                let look = m.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
                let first_turn = turns == 0;
                turns += 1;
                let _ = tx
                    .send(Ok(Event::default().data(
                        json!({ "type": "mote_speaker", "id": mid, "name": mname, "look": look }).to_string(),
                    )))
                    .await;
                let mut note = crate::motes::party_speaker_note(&party, &mid, &members);
                if let Some(persona) = crate::motes::persona_note(&mid) {
                    note.push_str("\n\n");
                    note.push_str(&persona);
                }
                let prompt = if first_turn {
                    message.clone()
                } else if let Some(from) = handed_from.as_deref() {
                    format!(
                        "{from} mentioned you in the party chat and passed the conversation to you. Answer {from} in the group, in your own voice and in character, building on what was just said. Keep it SHORT: one or two sentences, under 30 words, no lists or recaps. To keep the exchange going or bring in someone else, @mention them by name; when your point is made and the user should speak next, don't mention anyone."
                    )
                } else {
                    "It's your turn in the party chat. Reply to the user's last message in your own voice, building on what the others just said without repeating them. Keep it SHORT: one or two sentences, under 30 words, no lists or recaps. If another member should respond or add to what you said, @mention them by name; when you're done and the user should speak next, don't mention anyone.".to_string()
                };
                let turn = crate::crewgroup::GroupTurn {
                    speaker: mid.clone(),
                    history_before: first_turn.then(|| user_row_id.clone()),
                };
                let run_id = format!(
                    "party_{}_{}",
                    party_id,
                    &uuid::Uuid::new_v4().simple().to_string()[..8]
                );
                let stream = crate::agent::run_agent_turn(
                    chat_id.clone(),
                    run_id,
                    model_id.clone(),
                    prompt,
                    Vec::new(),
                    ctx_project.clone(),
                    plan_mode,
                    auto_approve,
                    false,
                    web_search,
                    Some(note),
                    crate::motes::jobs_data(&mid),
                    effort.clone(),
                    Some(turn),
                );
                let mut errored = false;
                let mut reply = String::new();
                {
                    futures_util::pin_mut!(stream);
                    while let Some(ev) = futures_util::StreamExt::next(&mut stream).await {
                        let val = ev.unwrap_or_default();
                        let ty = val.get("type").and_then(Value::as_str).unwrap_or("");
                        if ty == "delta" {
                            if let Some(t) = val.get("text").and_then(Value::as_str) {
                                reply.push_str(t);
                            }
                        }
                        if ty == "error" || ty == "needs_setup" {
                            errored = true;
                        }
                        let _ = tx
                            .send(Ok(Event::default().data(
                                serde_json::to_string(&val).unwrap_or_default(),
                            )))
                            .await;
                    }
                }
                if errored {
                    break;
                }
                if !allow_handoffs {
                    continue;
                }
                // Autonomous hand-off: members this reply addressed get the
                // next word, unless they are already waiting in the queue.
                for next_id in party_mentions_in(&reply, &members, &mid) {
                    let already = queue
                        .iter()
                        .any(|(q, _)| q.get("id").and_then(Value::as_str) == Some(next_id.as_str()));
                    if already {
                        continue;
                    }
                    if let Some(next) = members
                        .iter()
                        .find(|x| x.get("id").and_then(Value::as_str) == Some(next_id.as_str()))
                    {
                        queue.push_back((next.clone(), Some(mname.clone())));
                    }
                }
            }
            let _ = tx
                .send(Ok(Event::default().data(json!({ "type": "done" }).to_string())))
                .await;
            let _ = tx
                .send(Ok(Event::default().data(json!({ "type": "end" }).to_string())))
                .await;
        });
        return Sse::new(tokio_stream::wrappers::ReceiverStream::new(rx))
            .keep_alive(axum::response::sse::KeepAlive::default())
            .into_response();
    }

    // A chat started from (or belonging to) a mote: record it in the mote's
    // activity and let the mote carry the conversation in its own voice.
    if let Some(mote_id) = req.mote_id.as_deref() {
        crate::motes::note_message(mote_id, &chat_id, &req.message);
    }

    // Plan mode can be toggled by the explicit flag OR by keywords in the
    // message ("plan a feature", "create a plan", …). Mirrors the Python
    // backend so the same phrasings auto-enter plan mode.
    let mut plan_mode = req.plan_mode;
    if !plan_mode {
        let msg_lower = req.message.to_lowercase();
        const PLAN_KEYWORDS: &[&str] = &[
            "plan a ", "plan an ", "plan feature", "create a plan",
            "make a plan", "plan mode", "planda", "planla",
        ];
        if PLAN_KEYWORDS.iter().any(|k| msg_lower.contains(k)) {
            plan_mode = true;
        }
    }

    // Direct connections (Claude Code / Codex CLI): run the official local CLI
    // signed in on this computer. OpenCode Go models use the normal harness.
    if crate::direct::is_cli_model(&model_id) {
        let has_files = !req.attachments.is_empty();
        if has_files && req.message.trim().is_empty() {
            crate::agent::run_state::release_start(&chat_id);
            let wire = |val: Value| Ok::<Event, Infallible>(Event::default().data(serde_json::to_string(&val).unwrap_or_default()));
            let text = crate::direct::files_notice(&model_id);
            let events = vec![json!({ "type": "chat", "id": chat_id }), json!({ "type": "error", "text": text }), json!({ "type": "end" })];
            return Sse::new(futures_util::stream::iter(events).map(wire)).into_response();
        }
        let stream = crate::direct::stream_turn(
            chat_id,
            model_id,
            req.message,
            project_id,
            heads,
            crate::direct::Access::of(plan_mode, req.auto_approve_destructive),
            has_files,
        );
        let mapped = stream.map(|val| {
            let s = serde_json::to_string(&val).unwrap_or_default();
            Ok::<Event, Infallible>(Event::default().data(s))
        });
        return Sse::new(mapped).keep_alive(axum::response::sse::KeepAlive::default()).into_response();
    }

    // A press on an action card: record it, and tell this turn's model in the
    // trusted context block (never as message text, which anyone could type).
    let card_note = req
        .card_answer
        .as_ref()
        .and_then(|a| crate::cards::set_answer(&chat_id, &a.card_id, &a.value).ok())
        .and_then(|card| crate::cards::answer_note(&card));
    let mote_note = req.mote_id.as_deref().and_then(crate::motes::persona_note);
    let mote_jobs = req.mote_id.as_deref().and_then(crate::motes::jobs_data);
    let extra = [screen_context_block(req.screen_context.as_deref()), card_note, mote_note]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n");

    let mut context = (!extra.is_empty()).then_some(extra);
    if let Some(scope) = &req.browser_scope {
        crate::browser_scope::set(&chat_id, scope);
        let note = crate::browser_scope::describe(scope);
        context = Some(match context {
            Some(c) => format!("{c}\n\n{note}"),
            None => note,
        });
    }

    let stream = run_agent_turn(
        chat_id,
        req.run_id,
        model_id,
        req.message,
        req.attachments,
        project_id,
        plan_mode,
        req.auto_approve_destructive,
        req.artifact_mode,
        req.web_search_enabled,
        context,
        mote_jobs,
        req.effort.filter(|e| valid_effort(e)),
        None,
    );

    // A near-limit heads-up goes before anything else.
    let stream = futures_util::stream::iter(heads.into_iter().map(Ok)).chain(stream);

    // Map Value to Event
    let mapped = stream.map(|res| {
        let val = res.unwrap_or_default();
        let s = serde_json::to_string(&val).unwrap_or_default();
        Ok::<Event, Infallible>(Event::default().data(s))
    });

    Sse::new(mapped).keep_alive(axum::response::sse::KeepAlive::default()).into_response()
}

/// Per-turn note on what the user is looking at. Capped: it comes from the
/// local app, but a runaway string shouldn't eat the context window.
fn screen_context_block(ctx: Option<&str>) -> Option<String> {
    let ctx: String = ctx?.trim().chars().take(400).collect();
    (!ctx.is_empty()).then(|| {
        format!("## What the user has open
Next to this chat the user is looking at: {ctx}. When they say \"it\", \"this\" or \"this page\", they mean this one.")
    })
}

#[cfg(test)]
mod screen_context_tests {
    #[test]
    fn caps_and_skips_empty() {
        assert_eq!(super::screen_context_block(Some("  ")), None);
        assert_eq!(super::screen_context_block(None), None);
        let b = super::screen_context_block(Some(&"x".repeat(1000))).unwrap();
        assert!(b.contains(&"x".repeat(400)) && !b.contains(&"x".repeat(401)));
    }
}

// Onboarding Structs and Handlers

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct OnboardAnswer {
    pub key: String,
    pub question: String,
    pub answer: String,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CredentialPayload {
    pub shape: Option<String>,
    pub credential: Option<String>,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct OnboardBody {
    pub answers: Vec<OnboardAnswer>,
    pub credential: Option<CredentialPayload>,
    pub telemetry_enabled: Option<bool>,
}

pub async fn onboard_status() -> impl IntoResponse {
    let p = crate::paths::onboarding_path();
    let mut val = if p.exists() {
        let content = std::fs::read_to_string(&p).unwrap_or_default();
        serde_json::from_str::<Value>(&content).unwrap_or(json!({ "completed": false }))
    } else {
        json!({ "completed": false })
    };
    
    if let Some(obj) = val.as_object_mut() {
        obj.insert("zwork_md_exists".to_string(), json!(crate::paths::zwork_md_path().exists()));
    }
    Json(val)
}

pub async fn onboard_skip() -> impl IntoResponse {
    let p = crate::paths::onboarding_path();
    let _ = std::fs::write(&p, json!({ "completed": true, "skipped": true }).to_string());
    Json(json!({ "ok": true }))
}

pub async fn onboard_complete(Json(body): Json<OnboardBody>) -> impl IntoResponse {
    // 1. Save provider credential if present
    if let Some(cred) = body.credential {
        let mut s = settings::load();
        let shape = cred.shape.unwrap_or_else(|| "openai".to_string());
        let credkey = cred.credential.unwrap_or_else(|| "openai".to_string());
        let api_key = cred.api_key.unwrap_or_default();
        let base_url = cred.base_url.unwrap_or_default();
        let model_id = cred.model_id.unwrap_or_default();
        let model_name = cred.model_name.unwrap_or_else(|| model_id.clone());

        if !api_key.is_empty() {
            s.api_keys.insert(credkey.clone(), api_key);
        }
        if !base_url.is_empty() {
            s.provider_config
                .entry(credkey.clone())
                .or_insert_with(std::collections::HashMap::new)
                .insert("base_url".to_string(), base_url.clone());
        }
        if !model_id.is_empty() {
            let custom_id = if credkey == "zwork_router"
                || matches!(model_id.as_str(), "zwork-auto" | "zwork-apex" | "zwork-free" | "zwork-flash" | "zwork-pro" | "zwork-ultra")
            {
                Some(model_id.clone())
            } else {
                None
            };
            
            let is_safe = custom_id.as_ref().map(|id| crate::paths::is_safe_id(id)).unwrap_or(true);
            if is_safe {
                let m = settings::upsert_custom_model(
                    &mut s,
                    custom_id,
                    model_name,
                    shape,
                    credkey,
                    model_id,
                    base_url,
                );
                s.default_model = m.id;
            }
        }
        if let Some(tel) = body.telemetry_enabled {
            s.telemetry_enabled = tel;
        }
        settings::save(&mut s);
    }

    // 2. Build zwork.md personalization instructions
    let mut preferred_name = String::new(); // empty when left blank
    for ans in &body.answers {
        if ans.key == "name" || ans.key == "preferred_name" {
            preferred_name = ans.answer.trim().to_string();
            break;
        }
    }
    // Map answers by key
    let mut by_key = std::collections::HashMap::new();
    let mut qna_lines = Vec::new();
    for ans in &body.answers {
        if !ans.answer.trim().is_empty() {
            by_key.insert(ans.key.clone(), ans.answer.clone());
            qna_lines.push(format!("- {}\n  → {}", ans.question, ans.answer));
        }
    }

    let vibe = by_key.get("vibe").cloned().unwrap_or_else(|| "Balanced".to_string());
    let verbosity = by_key.get("verbosity").cloned().unwrap_or_else(|| "Balanced".to_string());
    let decisions = by_key.get("decisions").cloned().unwrap_or_else(|| "Balanced".to_string());
    let profession = by_key.get("profession").cloned().unwrap_or_else(|| "".to_string());
    let goal = by_key.get("goal").cloned().unwrap_or_else(|| "".to_string());

    let decisions_lower = decisions.to_lowercase();
    let decision_behavior = if decisions_lower.contains("walk") {
        "walk me through each decision briefly"
    } else {
        "just pick sensible defaults and act"
    };

    let md = format!(
        "# zWork personalization\n\n\
         ## About the user\n\n\
         - Name: {}\n\
         - Profession: {}\n\
         - Long-term goal: {}\n\n\
         ## Preferences\n\n\
         - Vibe: **{}**\n\
         - Verbosity: **{}**\n\
         - Decision style: **{}**\n\n\
         ## How to talk to me\n\n\
         - Match the **{}** tone — no filler, no over-explaining.\n\
         - Default reply length: **{}**.\n\
         - For multi-step work: {}.\n\
         {}\
         - Get on with the task, and keep talk about how you will do it short.\n\n\
         ---\n\n\
         ## Raw onboarding answers (for reference)\n\n\
         {}\n",
        if preferred_name.is_empty() { "(not specified)" } else { &preferred_name },
        if profession.is_empty() { "(not specified)" } else { &profession },
        if goal.is_empty() { "(not specified)" } else { &goal },
        vibe,
        verbosity,
        decisions,
        vibe,
        verbosity,
        decision_behavior,
        if preferred_name.is_empty() { "" } else { "- Address me by my first name occasionally, never overdone.\n" },
        qna_lines.join("\n")
    );

    let zmd_path = crate::paths::zwork_md_path();
    if let Some(parent) = zmd_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&zmd_path, md);

    // 3. Write onboarding complete file
    let onboarding_json = json!({
        "completed": true,
        "skipped": false,
        "display_name": preferred_name,
        "answers": body.answers,
        "zwork_md_path": zmd_path.to_string_lossy().to_string()
    });

    let p = crate::paths::onboarding_path();
    let _ = std::fs::write(&p, onboarding_json.to_string());

    Json(json!({ "ok": true }))
}

pub async fn list_skills() -> impl IntoResponse {
    let list = crate::skills::list_skills();
    let serialized: Vec<serde_json::Value> = list.into_iter().map(|s| {
        serde_json::json!({
            "slug": s.slug,
            "name": s.name,
            "description": s.description,
            "path": s.path.to_string_lossy().to_string(),
            "store_id": crate::skills_store::store_id(&s.path),
            "saved": crate::skills_store::saved_from_chat(&s.path),
            "source": s.source
        })
    }).collect();
    Json(serde_json::json!({ "skills": serialized }))
}

/// What `/` offers in the composer: prompt-file commands and skills.
pub async fn list_commands() -> impl IntoResponse {
    Json(json!({ "commands": crate::commands::list() }))
}

pub async fn list_projects() -> impl IntoResponse {
    let projects_dir = crate::paths::projects_dir();
    let mut projects = Vec::new();

    if let Ok(entries) = std::fs::read_dir(&projects_dir) {
        for entry in entries.flatten() {
            let meta_path = entry.path().join("project.json");
            if let Ok(content) = std::fs::read_to_string(&meta_path) {
                if let Ok(mut proj) = serde_json::from_str::<serde_json::Value>(&content) {
                    let id = proj.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    // No stat here: this runs at startup, and touching a folder in
                    // Documents or Downloads makes macOS ask for access. The files
                    // route reports folder_missing when the project is opened.
                    if let Some(folder) = project_folder_setting(&id) {
                        proj["folder"] = json!(folder.to_string_lossy());
                    }
                    projects.push(proj);
                }
            }
        }
    }

    // Sort by created_at descending
    projects.sort_by(|a, b| {
        let ta = a.get("created_at").and_then(|v| v.as_i64()).unwrap_or(0);
        let tb = b.get("created_at").and_then(|v| v.as_i64()).unwrap_or(0);
        tb.cmp(&ta)
    });

    Json(serde_json::json!({ "projects": projects }))
}

#[derive(Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon: String,
    /// Where the project lives on disk. Empty: a new folder in Documents/zWork.
    #[serde(default)]
    pub folder: String,
}

pub async fn create_project(Json(req): Json<CreateProjectRequest>) -> impl IntoResponse {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let now = chrono::Utc::now().timestamp_millis();

    let folder = if req.folder.trim().is_empty() {
        default_project_folder(&req.name)
    } else {
        std::path::PathBuf::from(req.folder.trim())
    };
    if let Some(problem) = folder_problem(&folder) {
        return Json(json!({ "error": problem }));
    }
    if let Err(e) = std::fs::create_dir_all(&folder) {
        return Json(json!({ "error": format!("Couldn't make the folder: {e}") }));
    }

    let project = serde_json::json!({
        "id": id,
        "name": req.name,
        "description": req.description,
        "icon": req.icon,
        "created_at": now,
        "updated_at": now,
        "chat_ids": [],
        "folder": folder.to_string_lossy(),
    });

    let dir = crate::paths::project_dir(&id);
    let _ = std::fs::create_dir_all(&dir);
    let meta_path = dir.join("project.json");
    let _ = std::fs::write(&meta_path, serde_json::to_string_pretty(&project).unwrap_or_default());

    let mut project = project;
    project["folder_missing"] = json!(false);
    Json(serde_json::json!({ "project": project }))
}

#[derive(Deserialize)]
pub struct UpdateProjectRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub starred: Option<bool>,
    pub icon: Option<String>,
    pub folder: Option<String>,
}

pub async fn update_project(
    Path(project_id): Path<String>,
    Json(req): Json<UpdateProjectRequest>,
) -> impl IntoResponse {
    let dir = crate::paths::project_dir(&project_id);
    let meta_path = dir.join("project.json");

    let mut project = match std::fs::read_to_string(&meta_path) {
        Ok(content) => serde_json::from_str::<serde_json::Value>(&content).unwrap_or_default(),
        Err(_) => return Json(json!({ "error": "Project not found" })),
    };

    if let Some(name) = req.name {
        project["name"] = json!(name);
    }
    if let Some(desc) = req.description {
        project["description"] = json!(desc);
    }
    if let Some(starred) = req.starred {
        project["starred"] = json!(starred);
    }
    if let Some(icon) = req.icon {
        project["icon"] = json!(icon);
    }
    if let Some(folder) = req.folder {
        let folder = std::path::PathBuf::from(folder.trim());
        if let Some(problem) = folder_problem(&folder) {
            return Json(json!({ "error": problem }));
        }
        if !folder.is_dir() {
            return Json(json!({ "error": "That folder doesn't exist" }));
        }
        project["folder"] = json!(folder.to_string_lossy());
    }
    project["updated_at"] = json!(chrono::Utc::now().timestamp_millis());

    let _ = std::fs::write(&meta_path, serde_json::to_string_pretty(&project).unwrap_or_default());

    if let Some(folder) = project_folder_setting(&project_id) {
        project["folder"] = json!(folder.to_string_lossy());
        project["folder_missing"] = json!(!folder.is_dir());
    }
    Json(json!({ "project": project }))
}

#[derive(Deserialize, Default)]
pub struct DeleteProjectQuery {
    #[serde(default)]
    pub delete_chats: bool,
}

/// Removes the project's own data (instructions, notes). Its chats move out of
/// it unless `delete_chats` is set. The folder the user chose is never touched;
/// files kept in zWork's own data (older projects) are copied out first.
pub async fn delete_project(
    Path(project_id): Path<String>,
    Query(q): Query<DeleteProjectQuery>,
) -> impl IntoResponse {
    let Some(dir) = safe_project_dir(&project_id) else {
        return Json(json!({ "ok": false, "error": "Project not found" }));
    };
    if !dir.exists() {
        return Json(json!({ "ok": false, "error": "Project not found" }));
    }
    // First, so a failed copy leaves the project as it was.
    let files = dir.join("files");
    if std::fs::read_dir(&files).is_ok_and(|mut d| d.next().is_some()) {
        let name = std::fs::read_to_string(dir.join("project.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|p| p.get("name").and_then(|v| v.as_str()).map(str::to_string))
            .unwrap_or_default();
        if let Err(e) = copy_project_files(&files, &default_project_folder(&name)) {
            return Json(json!({ "ok": false, "error": format!("Couldn't keep the project's files: {e}") }));
        }
    }
    for summary in chatstore::list_all() {
        if summary.get("project_id").and_then(|v| v.as_str()) != Some(project_id.as_str()) {
            continue;
        }
        let Some(chat_id) = summary.get("id").and_then(|v| v.as_str()) else { continue };
        if q.delete_chats {
            chatstore::delete(chat_id);
        } else {
            chatstore::set_project(chat_id, "");
        }
    }
    match std::fs::remove_dir_all(&dir) {
        Ok(_) => Json(json!({ "ok": true })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

pub async fn get_project_context(Path(project_id): Path<String>) -> impl IntoResponse {
    let dir = crate::paths::project_dir(&project_id);
    let ctx_path = dir.join("context.md");
    let content = std::fs::read_to_string(&ctx_path).unwrap_or_default();
    Json(json!({ "content": content }))
}

pub async fn put_project_context(
    Path(project_id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> impl IntoResponse {
    let dir = crate::paths::project_dir(&project_id);
    let _ = std::fs::create_dir_all(&dir);
    let ctx_path = dir.join("context.md");
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let _ = std::fs::write(&ctx_path, content);
    Json(json!({ "ok": true }))
}

pub async fn list_integrations() -> impl IntoResponse {
    let mut integrations: Vec<serde_json::Value> = Vec::new();

    // Detect Claude Code (claude CLI + ~/.claude/settings.json)
    let claude_path = which_tool("claude");
    let cc_settings = dirs::home_dir()
        .map(|h| h.join(".claude").join("settings.json"))
        .filter(|p| p.exists());
    let cc_detected = claude_path.is_some() || cc_settings.is_some();
    let cc_can_reuse = cc_settings.is_some();
    let cc_detail = if cc_can_reuse {
        format!(
            "claude CLI detected{}. Credentials available in ~/.claude/settings.json.",
            claude_path.as_deref().map(|p| format!(" at {p}")).unwrap_or_default()
        )
    } else if cc_detected {
        "claude CLI detected but no ~/.claude/settings.json found.".to_string()
    } else {
        "Claude Code is not installed on this machine.".to_string()
    };
    integrations.push(serde_json::json!({
        "id": "claude_code",
        "name": "Claude Code",
        "detected": cc_detected,
        "can_reuse_credentials": cc_can_reuse,
        "detail": cc_detail,
        "path": claude_path.unwrap_or_default(),
    }));

    // Detect Ollama
    let ollama_path = which_tool("ollama");
    let ollama_detected = ollama_path.is_some();
    integrations.push(serde_json::json!({
        "id": "ollama",
        "name": "Ollama",
        "detected": ollama_detected,
        "can_reuse_credentials": false,
        "detail": if ollama_detected {
            format!("Ollama detected{}. Add models via Settings → Models.", ollama_path.as_deref().map(|p| format!(" at {p}")).unwrap_or_default())
        } else {
            "Ollama is not installed on this machine.".to_string()
        },
        "path": ollama_path.unwrap_or_default(),
    }));

    // Detect OpenAI Codex CLI (~/.codex/)
    let codex_dir = dirs::home_dir().map(|h| h.join(".codex")).filter(|p| p.exists());
    integrations.push(serde_json::json!({
        "id": "codex",
        "name": "OpenAI Codex CLI",
        "detected": codex_dir.is_some(),
        "can_reuse_credentials": false,
        "detail": if codex_dir.is_some() {
            "Codex CLI config detected at ~/.codex/.".to_string()
        } else {
            "Codex CLI is not installed.".to_string()
        },
        "path": codex_dir.map(|p| p.display().to_string()).unwrap_or_default(),
    }));

    // Detect GitHub Copilot (~/.config/github-copilot/)
    let copilot_dir = dirs::home_dir()
        .map(|h| h.join(".config").join("github-copilot"))
        .filter(|p| p.exists());
    integrations.push(serde_json::json!({
        "id": "github_copilot",
        "name": "GitHub Copilot",
        "detected": copilot_dir.is_some(),
        "can_reuse_credentials": false,
        "detail": if copilot_dir.is_some() {
            "GitHub Copilot config detected at ~/.config/github-copilot/.".to_string()
        } else {
            "GitHub Copilot is not signed in on this machine.".to_string()
        },
        "path": copilot_dir.map(|p| p.display().to_string()).unwrap_or_default(),
    }));

    // Detect MLX (Apple Silicon local runtime). Only meaningful on arm64 macOS.
    if cfg!(target_arch = "aarch64") && cfg!(target_os = "macos") {
        let mlx_dir = dirs::home_dir().map(|h| h.join(".mlx")).filter(|p| p.exists());
        let mlx_detected = mlx_dir.is_some();
        integrations.push(serde_json::json!({
            "id": "mlx",
            "name": "MLX (Apple Silicon)",
            "detected": mlx_detected,
            "can_reuse_credentials": false,
            "detail": if mlx_detected {
                "MLX runtime detected. Local models are available on this Apple Silicon Mac.".to_string()
            } else {
                "MLX runtime not detected. Install mlx-lm to run local models.".to_string()
            },
            "path": mlx_dir.map(|p| p.display().to_string()).unwrap_or_default(),
        }));
    }

    Json(serde_json::json!({ "integrations": integrations }))
}

fn which_tool(name: &str) -> Option<String> {
    // Windows has no `which`; `where` prints every match, one per line.
    let mut cmd = std::process::Command::new(if cfg!(windows) { "where" } else { "which" });
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    let output = cmd.arg(name).output().ok()?;
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let path = stdout.lines().next().unwrap_or("").trim().to_string();
        if !path.is_empty() {
            return Some(path);
        }
    }
    None
}

#[derive(Deserialize)]
pub struct UpsertCustomModelRequest {
    pub id: Option<String>,
    pub name: String,
    pub shape: String,
    pub credential: String,
    pub model_id: String,
    #[serde(default)]
    pub base_url_override: String,
}

pub async fn list_custom_models() -> impl IntoResponse {
    let s = settings::load();
    Json(json!({ "custom_models": s.custom_models }))
}

pub async fn upsert_custom_model(
    Json(req): Json<UpsertCustomModelRequest>,
) -> impl IntoResponse {
    let id_opt = req.id.clone();
    if let Some(ref id) = id_opt {
        if !crate::paths::is_safe_id(id) {
            return (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid model_id" }))).into_response();
        }
    }

    // Validate shape + credential so garbage values can't be persisted. The
    // Python backend rejected these with a 400; without this, a bad shape
    // silently produces malformed provider requests later.
    let shape_ok = matches!(req.shape.as_str(), "" | "auto") || catalog::api_for_shape(&req.shape).is_some();
    if !shape_ok {
        return (axum::http::StatusCode::BAD_REQUEST, Json(json!({
            "error": format!("invalid shape '{}': use auto, anthropic, openai, openai-responses or google", req.shape)
        }))).into_response();
    }
    let credential_ok = settings::KNOWN_CREDENTIALS.contains(&req.credential.as_str())
        || catalog::global().provider(&req.credential).is_some()
        || (!req.base_url_override.trim().is_empty() && crate::paths::is_safe_id(&req.credential));
    if !credential_ok {
        return (axum::http::StatusCode::BAD_REQUEST, Json(json!({
            "error": format!("unknown provider '{}'", req.credential)
        }))).into_response();
    }

    let mut s = settings::load();
    let m = settings::upsert_custom_model(
        &mut s,
        id_opt,
        req.name,
        req.shape,
        req.credential,
        req.model_id,
        req.base_url_override,
    );
    settings::save(&mut s);
    
    Json(json!({
        "custom_models": s.custom_models,
        "id": m.id,
    })).into_response()
}

pub async fn delete_custom_model(
    Path(model_id): Path<String>,
) -> impl IntoResponse {
    if !crate::paths::is_safe_id(&model_id) {
        return (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid model_id" }))).into_response();
    }
    
    let mut s = settings::load();
    let ok = settings::remove_custom_model(&mut s, &model_id);
    if !ok {
        return (axum::http::StatusCode::NOT_FOUND, Json(json!({ "error": "model not found" }))).into_response();
    }
    
    if s.default_model == model_id {
        s.default_model = String::new();
    }
    settings::save(&mut s);
    
    Json(json!({
        "custom_models": s.custom_models,
    })).into_response()
}

// ─── Memory / User MD ─────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct ContentBody {
    pub content: String,
}

#[derive(Deserialize)]
pub struct TelegramSendBody {
    pub text: String,
}

/// Settings → Memory: everything zWork remembers, newest first, and where the files are.
pub async fn get_memory() -> impl IntoResponse {
    let entries = tokio::task::spawn_blocking(crate::memory::store::all).await.unwrap_or_default();
    Json(json!({
        "enabled": crate::memory::enabled(),
        "folder": crate::memory::store::dir().display().to_string(),
        "entries": entries,
    }))
}

#[derive(Deserialize)]
pub struct MemoryBody {
    #[serde(default)]
    pub id: String,
    pub title: Option<String>,
    pub body: Option<String>,
    pub kind: Option<String>,
}

fn memory_result(r: Result<crate::memory::store::Entry, String>) -> axum::response::Response {
    match r {
        Ok(e) => Json(json!({ "entry": e })).into_response(),
        Err(e) => (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// Add a memory by hand.
pub async fn add_memory(Json(b): Json<MemoryBody>) -> impl IntoResponse {
    let kind = b.kind.unwrap_or_default();
    let kind = if kind.trim().is_empty() { "fact".to_string() } else { kind };
    memory_result(crate::memory::store::create(&b.title.unwrap_or_default(), &b.body.unwrap_or_default(), &kind, "you"))
}

/// Change a memory's title, text or kind.
pub async fn update_memory(Json(b): Json<MemoryBody>) -> impl IntoResponse {
    memory_result(crate::memory::store::update(&b.id, b.title.as_deref(), b.body.as_deref(), b.kind.as_deref()))
}

/// Forget one memory (`?id=`), or everything when no id is given.
pub async fn delete_memory(
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    match q.get("id").map(|s| s.as_str()) {
        Some(id) if crate::memory::store::delete(id) => Json(json!({ "ok": true })).into_response(),
        Some(_) => (axum::http::StatusCode::NOT_FOUND, Json(json!({ "error": "No such memory." }))).into_response(),
        None => match crate::memory::store::delete_all() {
            Ok(()) => Json(json!({ "ok": true })).into_response(),
            Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
        },
    }
}

pub async fn get_user_md() -> impl IntoResponse {
    let content = std::fs::read_to_string(crate::paths::zwork_md_path()).unwrap_or_default();
    Json(json!({ "content": content }))
}

pub async fn put_user_md(Json(body): Json<ContentBody>) -> impl IntoResponse {
    let p = crate::paths::zwork_md_path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&p, &body.content);
    Json(json!({ "ok": true }))
}

pub async fn telegram_send(Json(body): Json<TelegramSendBody>) -> impl IntoResponse {
    match crate::telegram::send_message_from_settings(&body.text).await {
        Ok(msg) => Json(json!({ "ok": true, "message": msg })).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e }))
        ).into_response(),
    }
}

// ─── Telemetry ────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct TelemetryEventBody {
    pub event: String,
    pub session_id: Option<String>,
    pub properties: Option<Value>,
    pub ts: Option<u64>,
}

pub async fn telemetry_event(Json(body): Json<TelemetryEventBody>) -> impl IntoResponse {
    let s = settings::load();
    if !s.telemetry_enabled {
        return Json(json!({ "ok": true }));
    }

    let entry = json!({
        "event": body.event,
        "session_id": body.session_id,
        "properties": body.properties,
        "ts": body.ts.unwrap_or_else(|| {
            chrono::Utc::now().timestamp_millis() as u64
        }),
    });

    // Append JSONL line
    let log_path = crate::paths::telemetry_log_path();
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .and_then(|mut f| {
            use std::io::Write;
            writeln!(f, "{}", entry)
        });

    // Fire-and-forget to external endpoint if configured
    if let Ok(endpoint) = std::env::var("ZW_TELEMETRY_ENDPOINT") {
        if !endpoint.is_empty() {
            let _ = tokio::spawn(async move {
                let _ = reqwest::Client::new()
                    .post(&endpoint)
                    .json(&entry)
                    .timeout(std::time::Duration::from_secs(5))
                    .send()
                    .await;
            });
        }
    }

    Json(json!({ "ok": true }))
}

// ─── Chat answer-question ────────────────────────────────────────────────────

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct AnswerQuestionBody {
    pub answer: String,
    /// Optional: the specific question id (from the ask_question SSE event).
    /// When omitted, resolves the chat's most-recently-registered question.
    pub question_id: Option<String>,
}

pub async fn answer_question(
    Path(chat_id): Path<String>,
    Json(body): Json<AnswerQuestionBody>,
) -> impl IntoResponse {
    let ok = crate::agent::answer_pending_question(&chat_id, &body.answer, body.question_id.as_deref());
    Json(json!({ "success": ok }))
}

// ─── Action cards ────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct AnswerCardBody {
    pub value: String,
}

/// A press on an action card under a reply (`crate::cards`): "connected" or
/// "dismissed" for a connect card, "opened" for a Settings card. Saved on the
/// card so it shows the same after a reload. A finished connect continues
/// through the chat stream (`card_answer`) so the agent hears about it.
pub async fn answer_card(
    Path((chat_id, card_id)): Path<(String, String)>,
    Json(body): Json<AnswerCardBody>,
) -> impl IntoResponse {
    // A run still going rewrites its reply's activities as it works, which
    // would drop the answer; the app waits for the run to end first.
    if crate::agent::run_state::live_run(&chat_id).is_some() {
        return Json(json!({ "success": false, "error": "busy" }));
    }
    match crate::cards::set_answer(&chat_id, &card_id, &body.value) {
        Ok(card) => Json(json!({ "success": true, "card": card })),
        Err(e) => Json(json!({ "success": false, "error": e })),
    }
}

// ─── Chat truncate ───────────────────────────────────────────────────────────

pub async fn truncate_message(
    Path((chat_id, message_id)): Path<(String, String)>,
    Json(body): Json<PatchMessageRequest>,
) -> impl IntoResponse {
    let result = chatstore::truncate_at_message(&chat_id, &message_id, body.content);
    Json(json!({ "success": result.is_some(), "chat": result }))
}

#[derive(Deserialize, Default)]
pub struct RewindRequest {
    /// Position of the message among the chat's user messages (0-based) and
    /// its text: finds the message when the app's id isn't the stored one.
    #[serde(default)]
    pub user_index: Option<usize>,
    #[serde(default)]
    pub text: Option<String>,
}

/// Edit-message rollback: drop a user message and everything after it from
/// the chat (parked as a Versions branch), plus this chat's leftover run
/// sessions so a restart can't resume a run from the dropped turn.
pub async fn rewind_message(
    Path((chat_id, message_id)): Path<(String, String)>,
    body: Option<Json<RewindRequest>>,
) -> impl IntoResponse {
    if crate::agent::run_state::live_run(&chat_id).is_some() {
        return Json(json!({ "success": false, "error": "Stop the current reply before editing." }));
    }
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let fallback = match (body.user_index, body.text.as_deref()) {
        (Some(i), Some(t)) => Some((i, t)),
        _ => None,
    };
    match chatstore::rewind_before_message(&chat_id, &message_id, fallback) {
        Some(chat) => {
            crate::agent::harness_turn::delete_chat_sessions(&chat_id);
            Json(json!({ "success": true, "chat": chat }))
        }
        None => Json(json!({ "success": false, "error": "Message not found" })),
    }
}

#[derive(Deserialize)]
pub struct ForkChatRequest {
    pub at_message_id: Option<String>,
    #[serde(default)]
    pub before: bool,
}

/// Fork a chat at (or before) a message: ancestry copies into a new chat,
/// source untouched. Usage totals start at zero (pi fork policy).
pub async fn fork_chat(Path(chat_id): Path<String>, Json(body): Json<ForkChatRequest>) -> impl IntoResponse {
    // Forking mid-reply: bring the file up to date first, like opening the chat.
    crate::agent::harness_turn::save_live_reply(&chat_id).await;
    let result = chatstore::fork_chat(&chat_id, body.at_message_id.as_deref(), body.before);
    match result {
        Some(chat) => Json(json!({ "success": true, "chat": chat })),
        None => Json(json!({ "success": false, "error": "Chat or message not found" })),
    }
}

/// Parked branch tails (rewind history) for the branch picker.
pub async fn list_branches(Path(chat_id): Path<String>) -> impl IntoResponse {
    match chatstore::get(&chat_id) {
        Some(chat) => Json(json!({
            "branches": chat.branches.iter().map(|b| json!({
                "id": b.id,
                "created_at": b.created_at,
                "from_message_id": b.from_message_id,
                "message_count": b.messages.len(),
                "preview": b.messages.first()
                    .map(|m| chatstore::content_to_text(&m.content).chars().take(80).collect::<String>())
                    .unwrap_or_default(),
            })).collect::<Vec<_>>(),
        })),
        None => Json(json!({ "error": "Chat not found" })),
    }
}

pub async fn restore_branch(Path((chat_id, branch_id)): Path<(String, String)>) -> impl IntoResponse {
    let result = chatstore::restore_branch(&chat_id, &branch_id);
    Json(json!({ "success": result.is_some(), "chat": result }))
}

pub async fn delete_branch(Path((chat_id, branch_id)): Path<(String, String)>) -> impl IntoResponse {
    let result = chatstore::delete_branch(&chat_id, &branch_id);
    Json(json!({ "success": result.is_some(), "chat": result }))
}

// ─── Activity logs ───────────────────────────────────────────────────────────

pub async fn activity_logs() -> impl IntoResponse {
    let p = crate::paths::activity_log_path();
    let logs: Vec<Value> = if p.exists() {
        std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        vec![]
    };
    Json(json!({ "logs": logs }))
}

// ─── Project extras ───────────────────────────────────────────────────────────

pub async fn get_project_memory(Path(project_id): Path<String>) -> impl IntoResponse {
    let dir = crate::paths::project_dir(&project_id);
    let p = dir.join("project_memory.md");
    // Empty content hides the project page's "What zWork remembers" panel.
    let content = if crate::memory::enabled() { std::fs::read_to_string(&p).unwrap_or_default() } else { String::new() };
    Json(json!({ "content": content }))
}

pub async fn put_project_memory(
    Path(project_id): Path<String>,
    Json(body): Json<ContentBody>,
) -> impl IntoResponse {
    let dir = crate::paths::project_dir(&project_id);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("project_memory.md"), &body.content);
    Json(json!({ "ok": true }))
}

pub async fn get_project_timeline(Path(project_id): Path<String>) -> impl IntoResponse {
    let dir = crate::paths::project_dir(&project_id);
    let p = dir.join("timeline.md");
    let content = if crate::memory::enabled() { std::fs::read_to_string(&p).unwrap_or_default() } else { String::new() };
    Json(json!({ "content": content }))
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct UploadItem {
    pub client_id: Option<String>,
    pub name: String,
    #[serde(default = "default_octet_stream")]
    pub mime: String,
    #[serde(default = "default_file_kind")]
    pub kind: String,
    pub text_content: Option<String>,
    pub data_url: Option<String>,
}

fn default_octet_stream() -> String { "application/octet-stream".to_string() }
fn default_file_kind() -> String { "file".to_string() }

#[derive(Deserialize)]
pub struct UploadBody {
    pub files: Vec<UploadItem>,
}

/// The project's folder, or None when the id could step outside the projects folder.
fn safe_project_dir(project_id: &str) -> Option<std::path::PathBuf> {
    let id = project_id.trim();
    if id.is_empty() || id == "." || id == ".." || id.contains('/') || id.contains('\\') {
        return None;
    }
    Some(crate::paths::project_dir(id))
}

/// Just the file name from what a browser sent, so it can't point outside the folder.
fn clean_file_name(raw: &str) -> Option<String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let base: String = base.chars().filter(|c| !c.is_control()).collect();
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }
    Some(base)
}

/// `name`, or `name (2).ext`, `name (3).ext`… when that's taken.
fn free_file_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Older uploads were saved as `<32 hex>_<name>`; show them by their real name.
pub(crate) fn display_file_name(stored: &str) -> &str {
    match stored.split_once('_') {
        Some((prefix, rest))
            if prefix.len() == 32 && !rest.is_empty() && prefix.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            rest
        }
        _ => stored,
    }
}

/// Where a project lives: the folder the user chose, or, for projects made
/// before folders, its files folder in zWork's data. May not exist (moved, unplugged).
pub(crate) fn project_folder_setting(project_id: &str) -> Option<std::path::PathBuf> {
    let dir = safe_project_dir(project_id)?;
    let meta = std::fs::read_to_string(dir.join("project.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())?;
    match meta.get("folder").and_then(|v| v.as_str()).map(str::trim) {
        Some(f) if !f.is_empty() => Some(std::path::PathBuf::from(f)),
        _ => {
            let files = dir.join("files");
            let _ = std::fs::create_dir_all(&files);
            Some(files)
        }
    }
}

/// The project's folder when it's there to work in.
pub(crate) fn project_folder(project_id: &str) -> Option<std::path::PathBuf> {
    project_folder_setting(project_id).filter(|p| p.is_dir())
}

/// A new, unused folder for a project: Documents/zWork/<name>, or <name> (2)…
pub(crate) fn default_project_folder(name: &str) -> std::path::PathBuf {
    // On macOS, Documents is a protected folder: every unsigned update asks for
    // access again. The home folder isn't, so new projects go to ~/zWork there.
    let docs = if cfg!(target_os = "macos") {
        dirs::home_dir()
    } else {
        dirs::document_dir().or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
    }
    .unwrap_or_else(|| crate::paths::home_dir().join("projects-files"));
    let base = docs.join("zWork");
    let clean: String = name
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.trim().trim_matches('.').trim();
    let clean = if clean.is_empty() { "Project" } else { clean };
    let free = |p: &std::path::Path| !p.exists() || std::fs::read_dir(p).map_or(false, |mut d| d.next().is_none());
    let first = base.join(clean);
    if free(&first) {
        return first;
    }
    (2..1000).map(|n| base.join(format!("{clean} ({n})"))).find(|p| free(p)).unwrap_or(first)
}

/// Copies a project's own files folder to `to`, giving old uploads their real names back.
fn copy_project_files(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let stored = entry.file_name();
        let target = free_file_path(to, display_file_name(&stored.to_string_lossy()));
        if entry.file_type()?.is_dir() {
            copy_project_files(&entry.path(), &target)?;
        } else if entry.path().is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Why a folder can't hold a project, or None when it can.
pub(crate) fn folder_problem(folder: &std::path::Path) -> Option<&'static str> {
    if !folder.is_absolute() {
        return Some("Choose a folder on this computer");
    }
    if folder.exists() && !folder.is_dir() {
        return Some("That's a file, not a folder");
    }
    let norm = |p: &std::path::Path| p.components().collect::<std::path::PathBuf>();
    let folder = norm(folder);
    if folder.parent().is_none() {
        return Some("Choose a folder inside your home folder, not the whole disk");
    }
    if let Some(home) = dirs::home_dir().map(|h| norm(&h)) {
        if folder == home {
            return Some("Choose a folder inside your home folder, not the home folder itself");
        }
        let roots = [dirs::document_dir(), dirs::desktop_dir(), dirs::download_dir()];
        if roots.iter().flatten().any(|r| norm(r) == folder) {
            return Some("Choose a folder inside Documents, Desktop or Downloads, not the whole of it");
        }
        if folder.starts_with(home.join("Library")) {
            return Some("That folder belongs to the system");
        }
    }
    if folder.starts_with(norm(&crate::paths::home_dir())) {
        return Some("That folder is where zWork keeps its own data");
    }
    let s = folder.to_string_lossy().to_lowercase();
    let system = ["/system", "/library", "/applications", "/usr", "/bin", "/sbin", "/etc", "/private", "/var", "/opt", "/dev", "/volumes/recovery"];
    if cfg!(unix) && system.iter().any(|p| s == *p || s.starts_with(&format!("{p}/"))) {
        return Some("That folder belongs to the system");
    }
    if cfg!(windows) && (s.contains(":\\windows") || s.contains(":\\program files") || s.contains(":\\programdata")) {
        return Some("That folder belongs to the system");
    }
    None
}

/// Files at the top of a project's folder, sorted by name: (stored name, shown name, full path, size).
pub(crate) fn project_files(project_id: &str) -> Vec<(String, String, std::path::PathBuf, u64)> {
    let Some(dir) = project_folder(project_id) else { return Vec::new() };
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(5000)
        .filter_map(|entry| {
            let path = entry.path();
            let meta = path.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let stored = path.file_name()?.to_string_lossy().to_string();
            if stored.starts_with('.') || stored.starts_with("~$") || stored == "desktop.ini" {
                return None;
            }
            let shown = display_file_name(&stored).to_string();
            Some((stored, shown, path, meta.len()))
        })
        .collect();
    files.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    files
}

/// What the agent sees of a project's folder each turn: newest first, folders
/// summarised, at most `limit` lines. Nothing is read, only listed.
pub(crate) fn project_folder_listing(folder: &std::path::Path, limit: usize) -> (Vec<String>, usize) {
    let mut entries: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(5000)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.starts_with("~$") || name == "desktop.ini" {
                return None;
            }
            let meta = entry.metadata().ok()?;
            let when = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            let line = if meta.is_dir() {
                let count = std::fs::read_dir(entry.path()).map_or(0, |d| d.count());
                format!("{name}/ (folder, {count} items)")
            } else {
                format!("{name} ({})", human_size(meta.len()))
            };
            Some((when, line))
        })
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    let total = entries.len();
    (entries.into_iter().take(limit).map(|(_, l)| l).collect(), total)
}

fn human_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b / (1 << 10)),
        b => format!("{b} bytes"),
    }
}

pub async fn list_project_files(Path(project_id): Path<String>) -> impl IntoResponse {
    let files: Vec<_> = project_files(&project_id)
        .into_iter()
        .map(|(stored, shown, path, size)| {
            json!({ "name": stored, "display_name": shown, "size": size, "path": path.to_string_lossy() })
        })
        .collect();
    let folder_missing = project_folder_setting(&project_id).is_some_and(|f| !f.is_dir());
    Json(json!({ "files": files, "folder_missing": folder_missing }))
}

pub async fn upload_project_files(
    Path(project_id): Path<String>,
    Json(body): Json<UploadBody>,
) -> impl IntoResponse {
    let Some(dir) = project_folder(&project_id) else {
        return Json(json!({ "error": "Can't find this project's folder", "files": [] }));
    };
    let _ = std::fs::create_dir_all(&dir);
    let mut created = Vec::new();
    let mut failed = Vec::new();
    for item in &body.files {
        let Some(name) = clean_file_name(&item.name) else {
            failed.push(item.name.clone());
            continue;
        };
        let bytes = if let Some(ref text) = item.text_content {
            Some(text.as_bytes().to_vec())
        } else if let Some(ref data_url) = item.data_url {
            data_url.split_once(',').and_then(|(_, b64)| standard_b64_decode(b64).ok())
        } else {
            None
        };
        let path = free_file_path(&dir, &name);
        match bytes.map(|b| std::fs::write(&path, b)) {
            Some(Ok(())) => {
                let stored = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(name);
                created.push(json!({ "name": stored, "original_name": item.name, "path": path.to_string_lossy() }));
            }
            _ => failed.push(item.name.clone()),
        }
    }
    Json(json!({ "files": created, "failed": failed }))
}

pub async fn delete_project_file(
    Path((project_id, filename)): Path<(String, String)>,
) -> impl IntoResponse {
    // Only a plain name inside the project's files folder.
    if filename.contains('/') || filename.contains('\\') || filename == "." || filename == ".." {
        return Json(json!({ "error": "Invalid filename" }));
    }
    let Some(dir) = project_folder(&project_id) else {
        return Json(json!({ "error": "Can't find this project's folder" }));
    };
    let path = dir.join(&filename);
    if path.is_file() {
        match std::fs::remove_file(&path) {
            Ok(()) => Json(json!({ "ok": true })),
            Err(e) => Json(json!({ "error": e.to_string() })),
        }
    } else {
        Json(json!({ "error": "File not found" }))
    }
}

// ─── Uploads ──────────────────────────────────────────────────────────────────

pub async fn list_uploads() -> impl IntoResponse {
    let dir = crate::paths::workspace_uploads_dir();
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let size = path.metadata().map(|m| m.len()).unwrap_or(0);
            let mime = guess_mime(&name);
            let mut item = json!({ "name": name, "size": size, "mime": mime });
            // Include text preview for small text files
            if size < 100_000 && mime.starts_with("text/") || name.ends_with(".md") || name.ends_with(".json") {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    item.as_object_mut().unwrap().insert("content".to_string(), json!(content));
                }
            }
            files.push(item);
        }
    }
    Json(json!({ "files": files }))
}

pub async fn upload_files(Json(body): Json<UploadBody>) -> impl IntoResponse {
    let dir = crate::paths::workspace_uploads_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("Failed to create uploads directory: {}", e) }))).into_response();
    }
    let mut created = Vec::new();
    let mut errors = Vec::new();
    for item in &body.files {
        let id = uuid::Uuid::new_v4().simple();
        let filename = format!("{}_{}", id, sanitize_filename(&item.name));
        let path = dir.join(&filename);

        let write_result = if let Some(ref text) = item.text_content {
            std::fs::write(&path, text)
        } else if let Some(ref data_url) = item.data_url {
            let b64 = match data_url.split(',').nth(1) {
                Some(b) => b,
                None => {
                    errors.push(format!("{}: invalid data URL", item.name));
                    continue;
                }
            };
            match standard_b64_decode(b64) {
                Ok(bytes) => std::fs::write(&path, bytes),
                Err(e) => {
                    errors.push(format!("{}: base64 decode failed: {}", item.name, e));
                    continue;
                }
            }
        } else {
            errors.push(format!("{}: no content provided", item.name));
            continue;
        };

        if let Err(e) = write_result {
            errors.push(format!("{}: write failed: {}", item.name, e));
            continue;
        }

        created.push(json!({
            "id": id.to_string(),
            "client_id": item.client_id,
            "name": item.name,
            "filename": filename,
            "path": path.to_string_lossy(),
            "mime": item.mime,
            "size": path.metadata().map(|m| m.len()).unwrap_or(0),
        }));
    }

    if !errors.is_empty() && created.is_empty() {
        return (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": errors.join("; ") }))).into_response();
    }

    Json(json!({ "files": created, "errors": errors })).into_response()
}

pub async fn get_upload(Path(filename): Path<String>) -> impl IntoResponse {
    if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
        return (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": "Invalid filename" }))).into_response();
    }
    let path = crate::paths::workspace_uploads_dir().join(&filename);
    if !path.exists() {
        return (axum::http::StatusCode::NOT_FOUND, Json(json!({ "error": "File not found" }))).into_response();
    }
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mime = guess_mime(&filename);
            (axum::http::StatusCode::OK, [(axum::http::header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

// ─── Utility endpoints ────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct PythonRunRequest {
    pub code: String,
}

pub async fn run_python(Json(body): Json<PythonRunRequest>) -> impl IntoResponse {
    let tmp_dir = std::env::temp_dir();
    let tmp_path = tmp_dir.join(format!("zwork_run_{}.py", uuid::Uuid::new_v4().simple()));
    if let Err(e) = std::fs::write(&tmp_path, &body.code) {
        return Json(json!({ "stdout": "", "stderr": format!("Failed to write temp file: {}", e) }));
    }

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        crate::runtime::python()
            .arg(&tmp_path)
            .output(),
    ).await;

    let _ = std::fs::remove_file(&tmp_path);

    match result {
        Ok(Ok(output)) => Json(json!({
            "stdout": String::from_utf8_lossy(&output.stdout).to_string(),
            "stderr": String::from_utf8_lossy(&output.stderr).to_string(),
        })),
        Ok(Err(e)) => Json(json!({ "stdout": "", "stderr": e.to_string() })),
        Err(_) => Json(json!({ "stdout": "", "stderr": "Execution timed out (10s limit)" })),
    }
}

#[derive(Deserialize)]
pub struct ScrapeRequest {
    pub url: String,
}

pub async fn scrape_url(Json(body): Json<ScrapeRequest>) -> impl IntoResponse {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) zWork/1.0")
        .build()
        .unwrap_or_default();

    match client.get(&body.url).send().await {
        Ok(resp) => {
            let html = match resp.text_capped(http_body::API).await {
                Ok(html) => html,
                Err(e) => return Json(json!({ "error": format!("Failed to fetch: {e}"), "markdown": "", "title": "" })),
            };
            let title = extract_html_title(&html);
            let markdown = crate::harness::tools::web_fetch::html_to_markdown(&html);
            Json(json!({ "markdown": markdown, "title": title }))
        }
        Err(e) => Json(json!({ "error": format!("Failed to fetch: {}", e), "markdown": "", "title": "" })),
    }
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct RefactorRequest {
    pub code: String,
    pub instruction: String,
    #[serde(default = "default_clean")]
    pub mode: String,
}

fn default_clean() -> String { "clean".to_string() }

pub async fn refactor_code(Json(body): Json<RefactorRequest>) -> impl IntoResponse {
    let system = format!(
        "You are a code refactoring assistant. Given code and an instruction, return ONLY a JSON object with keys: refactored_code, explanation, steps (array of strings). No markdown fences.\n\nMODE: {}\nINSTRUCTION: {}",
        body.mode, body.instruction
    );
    let user_msg = format!("MODE: {}\nINSTRUCTION: {}\n\nCode:\n{}", body.mode, body.instruction, body.code);
    match crate::agent::harness_turn::complete_text(&system, &user_msg, 4096).await {
        Ok(content) => {
            let cleaned = content.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
            match serde_json::from_str::<Value>(cleaned) {
                Ok(parsed) => Json(parsed),
                Err(_) => Json(json!({ "refactored_code": content, "explanation": "", "steps": [] })),
            }
        }
        Err(e) => Json(json!({ "error": e })),
    }
}

#[derive(Deserialize)]
pub struct ExportRequest {
    pub content: String,
    #[serde(default = "default_export_title")]
    pub title: String,
}

fn default_export_title() -> String { "Document".to_string() }

/// Render a Rust string as a Python single-quoted literal (escaping backslash
/// and quote) so it can be interpolated safely into an inline `python3 -c`
/// script — used by the export handlers to inject the document title.
fn python_str_lit(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{}'", escaped)
}

/// Shared by both export scripts. `runs` splits a line into (text, kinds) with
/// kinds from "B" bold, "I" italic, "C" code; `clean` drops control characters,
/// which a Word file can't hold.
const EXPORT_INLINE_PY: &str = r#"
import re
INLINE = re.compile(r'(`[^`]+`|\*\*(?=\S).+?(?<=\S)\*\*(?!\*)|(?<![\w*])\*(?![\s*])[^*]+(?<!\s)\*(?![\w*])|(?<!\w)_(?![\s_])[^_]+(?<!\s)_(?!\w))')
def runs(text, kinds=''):
    out = []
    for i, part in enumerate(INLINE.split(text)):
        if not part: continue
        if i % 2 == 0: out.append((part, kinds))
        elif part[0] == '`': out.append((part[1:-1], kinds + 'C'))
        elif part[:2] == '**': out += runs(part[2:-2], kinds + 'B')
        else: out += runs(part[1:-1], kinds + 'I')
    return out
def plain(text):
    return ''.join(t for t, _ in runs(text))
def clean(line):
    return re.sub(r'[\x00-\x08\x0b-\x1f\x7f]', '', line.rstrip('\n'))
"#;

pub async fn export_docx(Json(body): Json<ExportRequest>) -> impl IntoResponse {
    // Use Python to convert markdown → docx via python-docx
    // Script and command block removed

    // Simpler approach: write to temp file, run python, read result
    let tmp_md = std::env::temp_dir().join(format!("zwork_export_{}.md", uuid::Uuid::new_v4().simple()));
    let tmp_docx = tmp_md.with_extension("docx");
    let _ = std::fs::write(&tmp_md, &body.content);

    let script = format!(r#"
from docx import Document
from docx.shared import Pt
{}
doc = Document()
doc.add_heading({}, level=0)
def add(text, style=None):
    p = doc.add_paragraph(style=style)
    for part, kinds in runs(text):
        run = p.add_run(part)
        run.bold = 'B' in kinds or None
        run.italic = 'I' in kinds or None
        if 'C' in kinds: run.font.name = 'Courier New'
def add_code(lines):
    run = doc.add_paragraph().add_run('\n'.join(lines))
    run.font.name = 'Courier New'
    run.font.size = Pt(9)
in_code = False
code_buf = []
with open({}, encoding='utf-8') as f:
    for line in f:
        line = clean(line)
        stripped = line.strip()
        if stripped.startswith('```'):
            if in_code:
                add_code(code_buf)
                code_buf = []
            in_code = not in_code
            continue
        if in_code:
            code_buf.append(line)
            continue
        if line.startswith('# '): doc.add_heading(plain(line[2:]), level=1)
        elif line.startswith('## '): doc.add_heading(plain(line[3:]), level=2)
        elif line.startswith('### '): doc.add_heading(plain(line[4:]), level=3)
        elif re.match(r'^[-*]\s+\[[ xX]\]\s', line):
            text = re.sub(r'^[-*]\s+\[[ xX]\]\s+', '', line)
            add(('☑ ' if line.lower().startswith(('- [x]', '* [x]')) else '☐ ') + text)
        elif line.startswith('- ') or line.startswith('* '): add(line[2:], 'List Bullet')
        # Numbered lines keep their own number: Word's list style would count on across lists.
        elif stripped: add(line)
if code_buf: add_code(code_buf)
doc.save({})
"#, EXPORT_INLINE_PY, python_str_lit(&body.title), python_str_lit(&tmp_md.to_string_lossy()), python_str_lit(&tmp_docx.to_string_lossy()));

    let result = crate::runtime::python()
        .arg("-c")
        .arg(&script)
        .output()
        .await;

    let _ = std::fs::remove_file(&tmp_md);

    match result {
        Ok(output) if output.status.success() && tmp_docx.exists() => {
            match std::fs::read(&tmp_docx) {
                Ok(bytes) => {
                    let _ = std::fs::remove_file(&tmp_docx);
                    let b64 = standard_b64_encode(&bytes);
                    Json(json!({ "data": format!("data:application/vnd.openxmlformats-officedocument.wordprocessingml.document;base64,{}", b64), "filename": format!("{}.docx", body.title) }))
                }
                Err(e) => Json(json!({ "error": format!("Failed to read docx: {}", e) })),
            }
        }
        Ok(output) => {
            let _ = std::fs::remove_file(&tmp_docx);
            Json(json!({ "error": String::from_utf8_lossy(&output.stderr).to_string() }))
        }
        Err(e) => Json(json!({ "error": format!("Failed to run python: {}", e) })),
    }
}

pub async fn export_pdf(Json(body): Json<ExportRequest>) -> impl IntoResponse {
    let tmp_md = std::env::temp_dir().join(format!("zwork_export_{}.md", uuid::Uuid::new_v4().simple()));
    let tmp_pdf = tmp_md.with_extension("pdf");
    let _ = std::fs::write(&tmp_md, &body.content);

    let script = format!(r#"
from fpdf import FPDF
import matplotlib, unicodedata
{}
# The built-in PDF fonts only cover Latin-1; matplotlib ships DejaVu.
fonts = matplotlib.get_data_path() + '/fonts/ttf/'
pdf = FPDF()
for style, name in (('', 'Sans'), ('B', 'Sans-Bold'), ('I', 'Sans-Oblique'), ('BI', 'Sans-BoldOblique')):
    pdf.add_font('Body', style, fonts + 'DejaVu' + name + '.ttf')
pdf.add_font('Code', '', fonts + 'DejaVuSansMono.ttf')
pdf.add_page()
pdf.set_auto_page_break(auto=True, margin=15)
missing = 0
def check(text):
    # Characters the font can't draw. Invisible ones (joiners, variation selectors) don't count.
    global missing
    missing += sum(1 for c in text if ord(c) not in pdf.current_font.cmap and not c.isspace()
        and unicodedata.category(c) != 'Cf' and not unicodedata.name(c, '').startswith('VARIATION SELECTOR'))
def block(text, h, font, style, size):
    pdf.set_font(font, style, size)
    check(text)
    pdf.multi_cell(0, h, text, align='L', new_x='LMARGIN', new_y='NEXT')
def add(text):
    for part, kinds in runs(text):
        if 'C' in kinds: pdf.set_font('Code', '', 9.5)
        else: pdf.set_font('Body', ''.join(k for k in 'BI' if k in kinds), 10)
        check(part)
        pdf.write(5.5, part)
    pdf.ln(5.5)
def add_code(lines):
    block('\n'.join(lines), 4.5, 'Code', '', 9)
block({}, 9, 'Body', 'B', 18)
pdf.ln(2)
in_code = False
code_buf = []
with open({}, encoding='utf-8') as f:
    for line in f:
        line = clean(line)
        stripped = line.strip()
        if stripped.startswith('```'):
            if in_code:
                add_code(code_buf)
                code_buf = []
            in_code = not in_code
            continue
        if in_code:
            code_buf.append(line)
            continue
        if line.startswith('# '): block(plain(line[2:]), 8, 'Body', 'B', 16)
        elif line.startswith('## '): block(plain(line[3:]), 7, 'Body', 'B', 14)
        elif line.startswith('### '): block(plain(line[4:]), 6, 'Body', 'B', 12)
        elif re.match(r'^[-*]\s+\[[ xX]\]\s', line):
            mark = '☑ ' if line.lower().startswith(('- [x]', '* [x]')) else '☐ '
            add(mark + re.sub(r'^[-*]\s+\[[ xX]\]\s+', '', line))
        elif line.startswith('- ') or line.startswith('* '): add('\u2022 ' + line[2:])
        elif stripped: add(line)
        else: pdf.ln(3)
if code_buf: add_code(code_buf)
pdf.output({})
print(missing)
"#, EXPORT_INLINE_PY, python_str_lit(&body.title), python_str_lit(&tmp_md.to_string_lossy()), python_str_lit(&tmp_pdf.to_string_lossy()));

    let result = crate::runtime::python()
        .arg("-c")
        .arg(&script)
        .output()
        .await;

    let _ = std::fs::remove_file(&tmp_md);

    let mut missing = String::from("0");
    let answer = match result {
        Ok(output) if output.status.success() && tmp_pdf.exists() => {
            match std::fs::read(&tmp_pdf) {
                Ok(bytes) => {
                    let _ = std::fs::remove_file(&tmp_pdf);
                    missing = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    let b64 = standard_b64_encode(&bytes);
                    Json(json!({ "data": format!("data:application/pdf;base64,{}", b64), "filename": format!("{}.pdf", body.title) }))
                }
                Err(e) => Json(json!({ "error": format!("Failed to read pdf: {}", e) })),
            }
        }
        Ok(output) => {
            let _ = std::fs::remove_file(&tmp_pdf);
            Json(json!({ "error": String::from_utf8_lossy(&output.stderr).to_string() }))
        }
        Err(e) => Json(json!({ "error": format!("Failed to run python: {}", e) })),
    };
    // How many characters the PDF's font had no picture for, so the app can say so.
    ([("x-zwork-missing-characters", missing)], answer)
}

pub async fn screenshot() -> impl IntoResponse {
    // Use zbctl to capture the browser screenshot
    match crate::zbctl::screenshot(None).await {
        Ok(result) => {
            // zbctl returns a JSON object with dataUrl field
            if let Ok(val) = serde_json::from_str::<Value>(&result) {
                let data_url = val.get("dataUrl")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&result)
                    .to_string();
                let filename = format!("screenshot_{}.png", chrono::Utc::now().timestamp_millis());
                let upload_dir = crate::paths::workspace_uploads_dir();
                let _ = std::fs::create_dir_all(&upload_dir);

                // Extract the base64 payload from a data URL. Handles any media
                // type (data:image/png;base64, …, data:image/jpeg;base64, …) by
                // splitting on the ";base64," marker. Falls back to the raw
                // string if this isn't a data URL at all.
                let b64_data = match data_url.split_once(";base64,") {
                    Some((_, payload)) => payload,
                    None => &data_url,
                };
                
                match standard_b64_decode(b64_data) {
                    Ok(bytes) => {
                        let save_path = upload_dir.join(&filename);
                        let _ = std::fs::write(&save_path, &bytes);
                        Json(json!({
                            "screenshot": data_url,
                            "path": save_path.to_string_lossy(),
                            "filename": filename,
                        }))
                    }
                    Err(e) => Json(json!({ "error": format!("Failed to decode screenshot: {}", e) })),
                }
            } else {
                Json(json!({ "error": "Invalid screenshot response from zbctl" }))
            }
        }
        Err(e) => Json(json!({ "error": format!("Screenshot failed (is zbctl running with Chrome connected?): {}", e) })),
    }
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

fn standard_b64_decode(input: &str) -> Result<Vec<u8>, String> {
    // Manual base64 decode without adding a dependency
    let trimmed = input.trim().replace('\n', "").replace('\r', "").replace(' ', "");
    let decoded = base64_decode_bytes(trimmed.as_bytes());
    decoded.ok_or_else(|| "Invalid base64".to_string())
}

fn standard_b64_encode(input: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::new();
    let chunks = input.chunks(3);
    for chunk in chunks {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        result.push(CHARS[((triple >> 18) & 0x3F) as usize] as char);
        result.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 { result.push(CHARS[((triple >> 6) & 0x3F) as usize] as char); } else { result.push('='); }
        if chunk.len() > 2 { result.push(CHARS[(triple & 0x3F) as usize] as char); } else { result.push('='); }
    }
    result
}

fn base64_decode_bytes(input: &[u8]) -> Option<Vec<u8>> {
    const TABLE: [i8; 256] = [
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,62,-1,-1,-1,63,
        52,53,54,55,56,57,58,59,60,61,-1,-1,-1,-1,-1,-1,
        -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9,10,11,12,13,14,
        15,16,17,18,19,20,21,22,23,24,25,-1,-1,-1,-1,-1,
        -1,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,
        41,42,43,44,45,46,47,48,49,50,51,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
    ];
    let mut result = Vec::new();
    let input: Vec<u8> = input.iter().filter(|&&b| b != b'=' && b != b'\n' && b != b'\r' && b != b' ').copied().collect();
    let chunks = input.chunks(4);
    for chunk in chunks {
        let mut acc: u32 = 0;
        let mut bits = 0;
        for &b in chunk {
            let v = TABLE[b as usize];
            if v < 0 { return None; }
            acc = (acc << 6) | (v as u32);
            bits += 6;
        }
        while bits >= 8 {
            bits -= 8;
            result.push((acc >> bits) as u8);
        }
    }
    Some(result)
}

fn guess_mime(filename: &str) -> String {
    let lower = filename.to_lowercase();
    if lower.ends_with(".png") { "image/png".to_string() }
    else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") { "image/jpeg".to_string() }
    else if lower.ends_with(".gif") { "image/gif".to_string() }
    else if lower.ends_with(".pdf") { "application/pdf".to_string() }
    else if lower.ends_with(".json") { "application/json".to_string() }
    else if lower.ends_with(".md") { "text/markdown".to_string() }
    else if lower.ends_with(".txt") { "text/plain".to_string() }
    else if lower.ends_with(".html") { "text/html".to_string() }
    else if lower.ends_with(".csv") { "text/csv".to_string() }
    else { "application/octet-stream".to_string() }
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn extract_html_title(html: &str) -> String {
    if let Some(start) = html.find("<title>") {
        if let Some(end) = html[start + 7..].find("</title>") {
            return html[start + 7..start + 7 + end].trim().to_string();
        }
    }
    String::new()
}

// ─── Tasks ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct TaskCreateUpdate {
    pub title: Option<String>,
    #[serde(default)]
    pub column: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub assignee: Option<String>,
}

#[derive(Deserialize)]
pub struct TaskColumnUpdate {
    pub column: String,
}

pub async fn list_tasks() -> impl IntoResponse {
    let tasks = crate::taskstore::get_tasks();
    Json(json!({ "tasks": tasks }))
}

pub async fn create_task_handler(Json(req): Json<TaskCreateUpdate>) -> impl IntoResponse {
    let task = crate::taskstore::create_task(
        req.title.unwrap_or_default(),
        req.column,
        req.description,
        req.priority,
        req.due_date,
        req.assignee,
    );
    Json(json!({ "task": task }))
}

pub async fn update_task_handler(
    Path(task_id): Path<String>,
    Json(req): Json<TaskCreateUpdate>,
) -> impl IntoResponse {
    match crate::taskstore::update_task(
        &task_id,
        req.title,
        req.column,
        req.description,
        req.priority,
        req.due_date,
        req.assignee,
    ) {
        Some(task) => Json(json!({ "task": task })),
        None => Json(json!({ "error": "Task not found" })),
    }
}

pub async fn update_task_column_handler(
    Path(task_id): Path<String>,
    Json(req): Json<TaskColumnUpdate>,
) -> impl IntoResponse {
    match crate::taskstore::update_task_column(&task_id, &req.column) {
        Some(task) => Json(json!({ "task": task })),
        None => Json(json!({ "error": "Task not found" })),
    }
}

pub async fn delete_task_handler(Path(task_id): Path<String>) -> impl IntoResponse {
    let ok = crate::taskstore::delete_task(&task_id);
    Json(json!({ "success": ok }))
}

// ─── Events ───────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct EventCreateUpdate {
    pub title: String,
    pub date: String,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
}

pub async fn list_events() -> impl IntoResponse {
    let events = crate::taskstore::get_events();
    Json(json!({ "events": events }))
}

pub async fn create_event_handler(Json(req): Json<EventCreateUpdate>) -> impl IntoResponse {
    let event = crate::taskstore::create_event(
        req.title,
        req.date,
        req.start_time,
        req.end_time,
    );
    Json(json!({ "event": event }))
}

pub async fn delete_event_handler(Path(event_id): Path<String>) -> impl IntoResponse {
    let ok = crate::taskstore::delete_event(&event_id);
    Json(json!({ "success": ok }))
}

// ─── Scheduled Tasks ──────────────────────────────────────────────────────────
//
// CRUD + manual "run now" for the scheduled-task dashboard. The agent itself
// creates tasks via the `manage_schedules` tool (conversational flow); these
// HTTP endpoints back the dashboard UI (list / edit / toggle / delete / run).

pub async fn list_schedules() -> impl IntoResponse {
    let running = crate::scheduler::running_ids().await;
    let tasks: Vec<Value> = crate::schedulestore::get_all()
        .into_iter()
        .map(|t| {
            let busy = running.contains(&t.id);
            let mut v = json!(t);
            v["running"] = json!(busy);
            v
        })
        .collect();
    Json(json!({ "tasks": tasks }))
}

#[derive(Deserialize)]
pub struct ScheduleCreate {
    pub title: String,
    pub prompt: String,
    /// Mote that owns this job ("" / omitted = a plain scheduled task).
    #[serde(default)]
    pub mote_id: Option<String>,
    #[serde(default)]
    pub interval_minutes: Option<u32>,
    #[serde(default)]
    pub daily_time: Option<String>,
    #[serde(default)]
    pub daily_weekdays: Option<Vec<u32>>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub crew_id: Option<String>,
    /// `"time"` (default) or `"email"`.
    #[serde(default)]
    pub trigger_type: Option<String>,
    #[serde(default)]
    pub email_from: Option<String>,
    #[serde(default)]
    pub email_subject_contains: Option<String>,
    /// Post only when the result changed since the last run.
    #[serde(default)]
    pub only_when_changed: Option<bool>,
}

pub async fn create_schedule(Json(req): Json<ScheduleCreate>) -> impl IntoResponse {
    let trigger = req.trigger_type.clone().unwrap_or_else(|| "time".to_string());
    if trigger == "email" {
        if let Err(e) = crate::schedulestore::check_email_trigger_allowed() {
            return Json(json!({ "error": e }));
        }
        if req.interval_minutes.is_some() || req.daily_time.is_some() {
            return Json(json!({ "error": "An email job runs when mail arrives: leave out interval_minutes and daily_time" }));
        }
        if let Err(e) = crate::schedulestore::check_email_filter(&req.email_from, &req.email_subject_contains) {
            return Json(json!({ "error": e }));
        }
    } else if trigger != "time" {
        return Json(json!({ "error": format!("Unknown trigger_type '{trigger}': use \"time\" or \"email\"") }));
    } else {
        // Mirror the tool's validation so the manual form path is equally safe.
        match (req.interval_minutes, req.daily_time.as_ref()) {
            (Some(_), Some(_)) => {
                return Json(json!({ "error": "Specify either interval_minutes OR daily_time, not both" }))
            }
            (None, None) => {
                return Json(json!({ "error": "A schedule is required: set interval_minutes or daily_time" }))
            }
            _ => {}
        }
        if let Some(m) = req.interval_minutes {
            if m < 15 {
                return Json(json!({ "error": format!("Minimum interval is 15 minutes. Got {}.", m) }));
            }
        }
    }
    if req.title.trim().is_empty() || req.prompt.trim().is_empty() {
        return Json(json!({ "error": "title and prompt are required" }));
    }
    let enabled = req.enabled.unwrap_or(true);
    if enabled
        && !crate::tools::tier_lifts_cap_pub()
        && crate::schedulestore::count_enabled() >= 3
    {
        return Json(json!({ "error": "Free tier is limited to 3 enabled scheduled tasks. Disable one or upgrade to Pro." }));
    }
    let mote_id = req
        .mote_id
        .map(|m| m.trim().to_string())
        .filter(|m| crate::motes::exists(m));
    let task = crate::schedulestore::create(crate::schedulestore::CreateParams {
        title: req.title,
        prompt: req.prompt,
        mote_id,
        trigger_type: Some(trigger),
        interval_minutes: req.interval_minutes,
        daily_time: req.daily_time,
        daily_weekdays: req.daily_weekdays,
        enabled: Some(enabled),
        notify_channel: Some("inbox".to_string()),
        model: req.model,
        crew_id: req.crew_id,
        email_from: req.email_from,
        email_subject_contains: req.email_subject_contains,
        only_when_changed: req.only_when_changed,
    });
    Json(json!({ "task": task }))
}

#[derive(Deserialize)]
pub struct ScheduleUpdate {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub interval_minutes: Option<Option<u32>>,
    #[serde(default)]
    pub daily_time: Option<Option<String>>,
    #[serde(default)]
    pub daily_weekdays: Option<Option<Vec<u32>>>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub model: Option<Option<String>>,
    #[serde(default)]
    pub crew_id: Option<String>,
    #[serde(default)]
    pub trigger_type: Option<String>,
    #[serde(default)]
    pub email_from: Option<Option<String>>,
    #[serde(default)]
    pub email_subject_contains: Option<Option<String>>,
    #[serde(default)]
    pub only_when_changed: Option<bool>,
}

pub async fn update_schedule(
    Path(task_id): Path<String>,
    Json(req): Json<ScheduleUpdate>,
) -> impl IntoResponse {
    // Enforce cap on enable (mirrors tool).
    if let Some(true) = req.enabled {
        let currently_enabled =
            crate::schedulestore::get(&task_id).map(|t| t.enabled).unwrap_or(false);
        if !currently_enabled
            && !crate::tools::tier_lifts_cap_pub()
            && crate::schedulestore::count_enabled() >= 3
        {
            return Json(json!({ "error": "Free tier is limited to 3 enabled scheduled tasks." }));
        }
    }
    if let Some(Some(m)) = req.interval_minutes {
        if m < 15 {
            return Json(json!({ "error": format!("Minimum interval is 15 minutes. Got {}.", m) }));
        }
    }
    let updated = crate::schedulestore::update(
        &task_id,
        crate::schedulestore::UpdateParams {
            title: req.title,
            prompt: req.prompt,
            trigger_type: req.trigger_type,
            interval_minutes: req.interval_minutes,
            daily_time: req.daily_time,
            daily_weekdays: req.daily_weekdays,
            enabled: req.enabled,
            notify_channel: None,
            model: req.model,
            crew_id: req.crew_id,
            email_from: req.email_from,
            email_subject_contains: req.email_subject_contains,
            only_when_changed: req.only_when_changed,
        },
    );
    match updated {
        Ok(task) => Json(json!({ "task": task })),
        Err(e) => Json(json!({ "error": e })),
    }
}

pub async fn delete_schedule(Path(task_id): Path<String>) -> impl IntoResponse {
    // Clean up the task's memory file too.
    let _ = std::fs::remove_file(crate::paths::task_memory_path(&task_id));
    let ok = crate::schedulestore::delete(&task_id);
    Json(json!({ "success": ok }))
}

/// Manually trigger a scheduled task out of band (the "Run now" button). Fires
/// the run asynchronously and returns immediately.
pub async fn run_schedule_now(Path(task_id): Path<String>) -> impl IntoResponse {
    match crate::schedulestore::get(&task_id) {
        Some(task) => {
            // Fire-and-forget on the tokio runtime. The scheduler's overlap
            // guard prevents a collision if the next scheduled tick is imminent.
            tokio::spawn(crate::scheduler::run_task_now(task));
            Json(json!({ "success": true, "message": "Task run started" }))
        }
        None => Json(json!({ "error": "Scheduled task not found" })),
    }
}

// ─── Inbox ────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct InboxQuery {
    pub unread: Option<bool>,
}

pub async fn list_inbox(Query(q): Query<InboxQuery>) -> impl IntoResponse {
    let items = crate::inboxstore::get_all(q.unread.unwrap_or(false));
    Json(json!({ "items": items, "unread_count": crate::inboxstore::get_all(true).len() }))
}

pub async fn mark_inbox_read(Path(item_id): Path<String>) -> impl IntoResponse {
    let ok = crate::inboxstore::mark_read(&item_id);
    Json(json!({ "success": ok }))
}

pub async fn mark_all_inbox_read() -> impl IntoResponse {
    let changed = crate::inboxstore::mark_all_read();
    Json(json!({ "success": true, "marked_read": changed }))
}

/// The user approved what a scheduled run left waiting.
pub async fn approve_inbox_item(Path(item_id): Path<String>) -> impl IntoResponse {
    let Some(action) = crate::inboxstore::take_pending(&item_id) else {
        return Json(json!({ "ok": false, "error": "This has already been handled." }));
    };
    let res = crate::connectors::composio::call_tool(&action.tool, action.params.clone()).await;
    if res.get("isError").and_then(|v| v.as_bool()).unwrap_or(false) {
        crate::inboxstore::restore_pending(&item_id, action);
        return Json(json!({ "ok": false, "error": "That didn't go through. Check the app is still connected, then try again." }));
    }
    crate::inboxstore::mark_action_done(&item_id);
    Json(json!({ "ok": true }))
}

pub async fn delete_inbox_item(Path(item_id): Path<String>) -> impl IntoResponse {
    let ok = crate::inboxstore::delete(&item_id);
    Json(json!({ "success": ok }))
}

#[derive(Deserialize)]
pub struct InboxIds {
    ids: Vec<String>,
}

#[derive(Deserialize)]
pub struct InboxDone {
    ids: Vec<String>,
    done: bool,
}

/// Move messages to Done, or back to the Inbox.
pub async fn set_inbox_done(Json(body): Json<InboxDone>) -> impl IntoResponse {
    let changed = crate::inboxstore::set_done(&body.ids, body.done);
    Json(json!({ "success": true, "changed": changed }))
}

pub async fn delete_inbox_items(Json(body): Json<InboxIds>) -> impl IntoResponse {
    let removed = crate::inboxstore::delete_many(&body.ids);
    Json(json!({ "success": true, "removed": removed }))
}

// ─── MCP ─────────────────────────────────────────────────────────────────────
// Connector management over `connectors::mcp`: list/add/remove/toggle servers
// in ~/.zwork/mcp.json, retry a connection, and import from other apps.

/// Managed runtime (Python + Node) status for Settings.
pub async fn runtime_status() -> impl IntoResponse {
    Json(json!({ "status": crate::runtime::status(), "dir": crate::runtime::dir() }))
}

/// Start (or retry) the managed runtime install.
pub async fn runtime_install() -> impl IntoResponse {
    crate::runtime::ensure_in_background();
    Json(json!({ "status": crate::runtime::status() }))
}

pub async fn mcp_servers() -> impl IntoResponse {
    let config_path = crate::connectors::mcp::config::config_path();
    let servers = crate::connectors::mcp::status().await;
    Json(json!({ "servers": servers, "config_path": config_path.to_string_lossy() }))
}

pub async fn mcp_tools() -> impl IntoResponse {
    let tools: Vec<Value> = crate::connectors::mcp::status()
        .await
        .into_iter()
        .flat_map(|s| {
            let server = s.name;
            s.tools.into_iter().map(move |t| {
                json!({
                    "name": crate::connectors::mcp::tool::tool_name(&server, &t.name),
                    "server": server,
                    "description": t.description,
                    "read_only": t.read_only,
                })
            })
        })
        .collect();
    Json(json!({ "tools": tools }))
}

#[derive(Deserialize)]
pub struct McpAddRequest {
    /// One server: `name` + a config entry in any dialect.
    name: Option<String>,
    config: Option<Value>,
    /// Or a pasted JSON snippet (`{"mcpServers": {...}}`, `{"name": {...}}`, …).
    paste: Option<String>,
}

/// Save one or more servers, then connect them so the reply says whether
/// they work.
pub async fn mcp_add(Json(req): Json<McpAddRequest>) -> impl IntoResponse {
    use crate::connectors::mcp;
    let specs = match (&req.name, &req.config, &req.paste) {
        (Some(name), Some(entry), _) => mcp::config::parse_entry(name.trim(), entry).into_iter().collect(),
        (_, _, Some(text)) => {
            let text = mcp::config::strip_jsonc(text);
            match serde_json::from_str::<Value>(&text) {
                Ok(doc) => mcp::parse_pasted(&doc),
                Err(e) => return (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": format!("That isn't valid JSON: {e}") }))),
            }
        }
        _ => Vec::new(),
    };
    if specs.is_empty() {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "error": "No server found — give it a command (e.g. `npx -y …`) or a URL." })),
        );
    }
    let mut results = Vec::new();
    for spec in specs {
        let name = spec.name.clone();
        if let Err(e) = mcp::upsert(spec) {
            return (axum::http::StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
        }
        let error = mcp::connect(&name).await.err();
        results.push(json!({ "name": name, "ok": error.is_none(), "error": error }));
    }
    (axum::http::StatusCode::OK, Json(json!({ "success": true, "results": results })))
}

pub async fn mcp_remove(Path(name): Path<String>) -> impl IntoResponse {
    match crate::connectors::mcp::remove(&name) {
        Ok(found) => Json(json!({ "success": found })),
        Err(e) => Json(json!({ "success": false, "error": e })),
    }
}

#[derive(Deserialize)]
pub struct McpEnabledRequest {
    enabled: bool,
}

pub async fn mcp_set_enabled(Path(name): Path<String>, Json(req): Json<McpEnabledRequest>) -> impl IntoResponse {
    use crate::connectors::mcp;
    match mcp::set_enabled(&name, req.enabled) {
        Ok(true) if req.enabled => {
            let error = mcp::connect(&name).await.err();
            Json(json!({ "success": true, "error": error }))
        }
        Ok(found) => Json(json!({ "success": found })),
        Err(e) => Json(json!({ "success": false, "error": e })),
    }
}

pub async fn mcp_connect(Path(name): Path<String>) -> impl IntoResponse {
    match crate::connectors::mcp::connect(&name).await {
        Ok(()) => Json(json!({ "success": true })),
        Err(e) => Json(json!({ "success": false, "error": e })),
    }
}

pub async fn mcp_discover() -> impl IntoResponse {
    Json(crate::connectors::mcp::discover())
}

#[derive(Deserialize)]
pub struct McpImportRequest {
    /// Source id from `/api/mcp/discover` (e.g. `cursor`).
    source: String,
    /// Server names to import; empty imports all not already added.
    #[serde(default)]
    names: Vec<String>,
}

pub async fn mcp_import(Json(req): Json<McpImportRequest>) -> impl IntoResponse {
    use crate::connectors::mcp;
    let existing: Vec<String> = mcp::config::load().into_iter().map(|s| s.name).collect();
    let Some((_, specs)) = mcp::config::discover().into_iter().find(|(src, _)| src.id == req.source) else {
        return Json(json!({ "success": false, "error": "nothing to import from that app" }));
    };
    let mut imported = Vec::new();
    for spec in specs {
        let wanted = if req.names.is_empty() { !existing.contains(&spec.name) } else { req.names.contains(&spec.name) };
        if !wanted {
            continue;
        }
        let name = spec.name.clone();
        if let Err(e) = mcp::upsert(spec) {
            return Json(json!({ "success": false, "error": e, "imported": imported }));
        }
        imported.push(name);
    }
    // Connect in the background; the settings list shows progress.
    crate::connectors::mcp::warm_up();
    Json(json!({ "success": true, "imported": imported }))
}

// ─── Composio ────────────────────────────────────────────────────────────────
// These proxy through the zWork cloud server (api.tryzwork.app), which owns the
// real Composio SDK + platform API key. See `composio.rs` and
// `cloud-src/api/src/main.rs` (composio_* handlers).

pub async fn composio_status() -> impl IntoResponse {
    let s = crate::connectors::composio::status().await;
    crate::mail::connector::remember(&s);
    Json(s)
}

/// Composio is configured entirely server-side; there's no client API key to
/// set. We accept the POST for compatibility with the Python-era UI and report
/// where configuration actually happens.
pub async fn composio_set_config() -> impl IntoResponse {
    Json(json!({
        "ok": true,
        "configured": crate::connectors::composio::is_configured(),
        "note": "Composio is configured via the zWork Cloud account token (zwork_router).",
    }))
}

pub async fn composio_accounts() -> impl IntoResponse {
    Json(crate::connectors::composio::accounts().await)
}

#[derive(Deserialize)]
pub struct ComposioAppRequest {
    pub app: String,
}

pub async fn composio_connect(Json(body): Json<ComposioAppRequest>) -> impl IntoResponse {
    match crate::connectors::composio::connect(body.app.trim()).await {
        Ok(v) => Json(v).into_response(),
        Err(msg) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "error": msg })),
        )
            .into_response(),
    }
}

pub async fn composio_disconnect(Json(body): Json<ComposioAppRequest>) -> impl IntoResponse {
    match crate::connectors::composio::disconnect(body.app.trim()).await {
        Ok(v) => Json(v).into_response(),
        Err(msg) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "error": msg })),
        )
            .into_response(),
    }
}

/// Returns a curated list of supported apps so the Connectors page grid renders.
pub async fn composio_apps() -> impl IntoResponse {
    Json(crate::connectors::composio::apps())
}

/// The Connectors storefront's inventory: Composio's Toolkit Catalog, live
/// through zWork Cloud or from the bundled snapshot.
// ---- Skills storefront (skills.sh) ----

fn store_result(r: Result<serde_json::Value, String>) -> axum::response::Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            let status = match e.as_str() {
                "skills_unreachable" => axum::http::StatusCode::BAD_GATEWAY,
                "skill_not_found" => axum::http::StatusCode::NOT_FOUND,
                "skill_name_taken" | "skill_pack_running" => axum::http::StatusCode::CONFLICT,
                "skill_write_failed" | "skill_remove_failed" => axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                _ if e.starts_with("skills_") => axum::http::StatusCode::BAD_GATEWAY,
                _ => axum::http::StatusCode::BAD_REQUEST,
            };
            (status, Json(json!({ "error": e }))).into_response()
        }
    }
}

pub async fn skills_store_shelf() -> impl IntoResponse {
    Json(crate::skills_store::shelf())
}

pub async fn skills_store_browse(
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> axum::response::Response {
    store_result(crate::skills_store::browse(q.get("category").map(String::as_str).unwrap_or("popular")).await)
}

pub async fn skills_store_pack_progress() -> impl IntoResponse {
    Json(crate::skills_store::pack_progress())
}

pub async fn skills_store_install_pack() -> axum::response::Response {
    store_result(crate::skills_store::install_pack().await)
}

pub async fn skills_store_search(
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> axum::response::Response {
    store_result(crate::skills_store::search(q.get("q").map(String::as_str).unwrap_or("")).await)
}

pub async fn skills_store_detail(
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> axum::response::Response {
    store_result(crate::skills_store::detail(q.get("id").map(String::as_str).unwrap_or("")).await)
}

#[derive(serde::Deserialize)]
pub struct SkillStoreInstall {
    pub id: String,
}

pub async fn skills_store_install(Json(req): Json<SkillStoreInstall>) -> axum::response::Response {
    store_result(crate::skills_store::install(&req.id).await)
}

#[derive(serde::Deserialize)]
pub struct SkillStoreRemove {
    pub name: String,
}

pub async fn skills_store_remove(Json(req): Json<SkillStoreRemove>) -> axum::response::Response {
    store_result(crate::skills_store::remove(&req.name))
}

pub async fn composio_catalog() -> impl IntoResponse {
    Json(crate::connectors::composio::catalog().await)
}

// ---- Ollama ----

#[derive(serde::Deserialize)]
pub struct OllamaModelsRequest {
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
}

#[derive(serde::Deserialize)]
pub struct OllamaPullRequest {
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
}

/// Default Ollama daemon address. Both the model-list and pull paths fall back
/// to this when the user hasn't supplied an explicit base_url — so the common
/// case (Ollama running locally on its default port) works with zero config.
const OLLAMA_DEFAULT_BASE: &str = "http://localhost:11434";

/// Check if an Ollama URL is safe to proxy (SSRF protection).
fn is_safe_ollama_url(url: &str) -> bool {
    let url = url.trim().trim_end_matches('/');
    // Allow localhost variants
    if url.starts_with("http://localhost:") || url.starts_with("http://127.0.0.1:") {
        return true;
    }
    // Allow official Ollama cloud
    if url.contains("ollama.com") {
        return true;
    }
    // Allow private network ranges (192.168.x.x, 10.x.x.x, 172.16-31.x.x)
    if url.starts_with("http://192.168.") || url.starts_with("http://10.") {
        return true;
    }
    if url.starts_with("http://172.") {
        if let Some(rest) = url.strip_prefix("http://172.") {
            if let Some(octet_str) = rest.split('.').next() {
                if let Ok(octet) = octet_str.parse::<u8>() {
                    if octet >= 16 && octet <= 31 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Resolve the user-supplied base_url to a canonical Ollama API root (no
/// trailing slash, no `/v1` suffix). Empty input → default localhost. Any
/// `/v1` suffix is stripped because we use the *native* Ollama API
/// (`/api/tags`, `/api/pull`), not the OpenAI-compat layer — this avoids the
/// double-`/v1` trap where `{base}/v1` + `/v1/models` produced a 404.
fn ollama_api_base(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return OLLAMA_DEFAULT_BASE.to_string();
    }
    // Strip a trailing /v1 or /v1/ so callers can safely append /api/... below.
    trimmed
        .strip_suffix("/v1")
        .unwrap_or(trimmed)
        .to_string()
}

pub async fn ollama_models(
    Json(req): Json<OllamaModelsRequest>,
) -> impl IntoResponse {
    // Empty base_url is the common case — default it instead of rejecting.
    // The SSRF guard only runs on an explicitly-provided URL.
    let base = if req.base_url.trim().is_empty() {
        OLLAMA_DEFAULT_BASE.to_string()
    } else {
        if !is_safe_ollama_url(&req.base_url) {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!({ "error": "URL not allowed. Only localhost, private IPs, and ollama.com are permitted." })),
            ).into_response();
        }
        ollama_api_base(&req.base_url)
    };

    // Use the NATIVE Ollama list endpoint (/api/tags). The previous code used
    // /v1/models, which (a) double-suffixed when the user typed the /v1
    // placeholder, and (b) returns {data:[...]} while the frontend expects
    // {models:[...]}. /api/tags returns {models:[{name, ...}]} directly.
    let models_url = format!("{base}/api/tags");

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap_or_default();

    let mut request = client.get(&models_url);
    if !req.api_key.is_empty() {
        request = request.header("authorization", format!("Bearer {}", req.api_key));
    }

    match request.send().await {
        Ok(resp) => {
            let status = resp.status();
            match resp.text_capped(http_body::API).await {
                Ok(body) => {
                    if !status.is_success() {
                        return (status, Json(json!({ "error": body }))).into_response();
                    }
                    // Map Ollama's {models:[{name,...}]} → {models:[{id,name}]}.
                    // `name` is the canonical tag (e.g. "llama3.2:latest"); copy
                    // it to `id` so the frontend's chip list keys on it. Drop
                    // embedding models (capability "embedding") since they
                    // can't drive a chat.
                    let mapped = serde_json::from_str::<Value>(&body)
                        .ok()
                        .and_then(|v| v.get("models").cloned())
                        .and_then(|models| models.as_array().cloned())
                        .map(|arr| {
                            let ids: Vec<Value> = arr
                                .iter()
                                .filter(|m| {
                                    // Skip embedding-only models — they can't chat.
                                    let caps = m
                                        .get("capabilities")
                                        .and_then(|c| c.as_array())
                                        .map(|a| {
                                            a.iter().any(|x| {
                                                x.as_str()
                                                    .map(|s| s == "completion" || s == "tools")
                                                    .unwrap_or(false)
                                            })
                                        })
                                        .unwrap_or(true); // keep if capabilities absent
                                    caps
                                })
                                .map(|m| {
                                    let name = m
                                        .get("name")
                                        .and_then(|n| n.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    json!({ "id": name, "name": name })
                                })
                                .filter(|m| !m["id"].as_str().unwrap_or("").is_empty())
                                .collect();
                            json!({ "models": ids })
                        })
                        .unwrap_or_else(|| json!({ "models": [] }));
                    Json(mapped).into_response()
                }
                Err(e) => (
                    axum::http::StatusCode::BAD_GATEWAY,
                    Json(json!({ "error": format!("Failed to read response: {e}") })),
                ).into_response(),
            }
        }
        Err(e) => (
            axum::http::StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("Failed to connect to Ollama: {e}. Is Ollama running at {base}?") })),
        ).into_response(),
    }
}

/// Pull an Ollama model. Streams NDJSON progress lines from Ollama's
/// `/api/pull` as Server-Sent-Events so the frontend can show live download
/// progress. This is the "auto-pull" capability — the user types a model name
/// (or it's triggered by a "model not found" detection) and the model is
/// fetched without leaving zWork.
pub async fn ollama_pull(
    Json(req): Json<OllamaPullRequest>,
) -> Response {
    let base = if req.base_url.trim().is_empty() {
        OLLAMA_DEFAULT_BASE.to_string()
    } else {
        if !is_safe_ollama_url(&req.base_url) {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!({ "error": "URL not allowed. Only localhost, private IPs, and ollama.com are permitted." })),
            ).into_response();
        }
        ollama_api_base(&req.base_url)
    };

    let pull_url = format!("{base}/api/pull");

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3600)) // pulls can be long
        .build()
        .unwrap_or_default();

    let mut post = client
        .post(&pull_url)
        .json(&json!({ "name": req.model, "stream": true }));
    if !req.api_key.is_empty() {
        post = post.header("authorization", format!("Bearer {}", req.api_key));
    }

    let resp = match post.send().await {
        Ok(r) => r,
        Err(e) => {
            return (
                axum::http::StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("Failed to connect to Ollama: {e}. Is Ollama running at {base}?") })),
            ).into_response();
        }
    };

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.error_text().await;
        return (
            status,
            Json(json!({ "error": body.chars().take(400).collect::<String>() })),
        ).into_response();
    }

    // Ollama streams newline-delimited JSON: {"status":"pulling manifest"},
    // {"status":"downloading","digest":"...","total":N,"completed":M}, ...,
    // {"status":"success"}. Re-emit each parsed record as an axum SSE `Event`
    // so the frontend's fetch reader can parse progress incrementally.
    // reqwest's chunk boundaries don't align with newlines, so we buffer and
    // split on '\n'.
    let body_stream = resp.bytes_stream().map(|chunk| {
        let bytes = chunk.unwrap_or_default();
        Ok::<_, std::convert::Infallible>(String::from_utf8_lossy(&bytes).to_string())
    });

    let sse_stream = tokio_stream::wrappers::ReceiverStream::new({
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Event, std::convert::Infallible>>(32);
        tokio::spawn(async move {
            let mut buf = String::new();
            let mut s = Box::pin(body_stream);
            while let Some(chunk) = s.next().await {
                buf.push_str(&chunk.unwrap_or_default());
                while let Some(idx) = buf.find('\n') {
                    let line: String = buf.drain(..=idx).collect();
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let event = Event::default().data(trimmed);
                    if tx.send(Ok(event)).await.is_err() {
                        return; // client disconnected
                    }
                }
            }
            let trailing = buf.trim();
            if !trailing.is_empty() {
                let _ = tx.send(Ok(Event::default().data(trailing))).await;
            }
            let _ = tx.send(Ok(Event::default().data("[DONE]"))).await;
        });
        rx
    });

    Sse::new(sse_stream).into_response()
}

#[cfg(test)]
mod claude_model_tests {
    use super::resolve_claude_alias;

    #[test]
    fn aliases_follow_claude_code() {
        let none = |_: &str| None;
        assert_eq!(resolve_claude_alias("opus[1m]", none), "claude-opus-5-5");
        assert_eq!(resolve_claude_alias("deepseek-v4-pro", none), "deepseek-v4-pro");
        let pinned = |k: &str| (k == "ANTHROPIC_DEFAULT_SONNET_MODEL").then(|| "glm-5".to_string());
        assert_eq!(resolve_claude_alias("sonnet", pinned), "glm-5");
    }
}

#[cfg(test)]
mod project_file_tests {
    use super::{clean_file_name, copy_project_files, display_file_name, folder_problem, free_file_path, project_folder_listing, safe_project_dir};

    #[test]
    fn project_folders_stay_out_of_whole_drives_and_system_places() {
        // folder_problem reads zWork's home folder; other tests point it elsewhere.
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = dirs::home_dir().unwrap();
        assert!(folder_problem(std::path::Path::new("relative/path")).is_some());
        assert!(folder_problem(std::path::Path::new("/")).is_some());
        assert!(folder_problem(&home).is_some());
        assert!(folder_problem(&home.join("Library/Caches/x")).is_some());
        if let Some(docs) = dirs::document_dir() {
            assert!(folder_problem(&docs).is_some());
            assert!(folder_problem(&docs.join("Taxes 2026")).is_none());
        }
        assert!(folder_problem(&crate::paths::home_dir().join("projects")).is_some());
        if cfg!(unix) {
            assert!(folder_problem(std::path::Path::new("/System/Library")).is_some());
            assert!(folder_problem(std::path::Path::new("/usr/local/bin")).is_some());
        }
    }

    #[test]
    fn the_folder_listing_is_newest_first_and_capped() {
        let dir = std::env::temp_dir().join(format!("zwork-pl-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("Receipts")).unwrap();
        std::fs::write(dir.join(".DS_Store"), b"x").unwrap();
        for n in 0..5 {
            std::fs::write(dir.join(format!("f{n}.txt")), vec![0u8; 2048]).unwrap();
        }
        let (lines, total) = project_folder_listing(&dir, 3);
        assert_eq!(total, 6);
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|l| !l.contains(".DS_Store")));
        let (all, _) = project_folder_listing(&dir, 10);
        assert!(all.iter().any(|l| l == "Receipts/ (folder, 0 items)"));
        assert!(all.iter().any(|l| l == "f0.txt (2 KB)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upload_names_stay_inside_the_folder() {
        assert_eq!(clean_file_name("receipts.csv").as_deref(), Some("receipts.csv"));
        assert_eq!(clean_file_name("../../etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(clean_file_name("C:\\Users\\me\\tax.pdf").as_deref(), Some("tax.pdf"));
        assert_eq!(clean_file_name(".."), None);
        assert_eq!(clean_file_name("dir/"), None);
        assert!(safe_project_dir("..").is_none());
        assert!(safe_project_dir("a/b").is_none());
    }

    #[test]
    fn old_hashed_names_show_the_real_name() {
        assert_eq!(display_file_name("5745b3e87cae40f4942e66a319160c11_receipts.csv"), "receipts.csv");
        assert_eq!(display_file_name("my_notes.txt"), "my_notes.txt");
        assert_eq!(display_file_name("receipts.csv"), "receipts.csv");
    }

    #[test]
    fn a_deleted_projects_own_files_are_kept_under_their_real_names() {
        let dir = std::env::temp_dir().join(format!("zwork-pk-{}", uuid::Uuid::new_v4().simple()));
        let (from, to) = (dir.join("files"), dir.join("kept"));
        std::fs::create_dir_all(from.join("2026")).unwrap();
        std::fs::write(from.join("5745b3e87cae40f4942e66a319160c11_a.csv"), b"old").unwrap();
        std::fs::write(from.join("a.csv"), b"new").unwrap();
        std::fs::write(from.join("2026/tax.pdf"), b"tax").unwrap();
        copy_project_files(&from, &to).unwrap();
        let mut both = [std::fs::read(to.join("a.csv")).unwrap(), std::fs::read(to.join("a (2).csv")).unwrap()];
        both.sort();
        assert_eq!(both, [b"new".to_vec(), b"old".to_vec()]);
        assert_eq!(std::fs::read(to.join("2026/tax.pdf")).unwrap(), b"tax");
        // A place that can't be written to is an error, so nothing gets deleted.
        assert!(copy_project_files(&from, &from.join("a.csv")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_upload_with_the_same_name_gets_a_number() {
        let dir = std::env::temp_dir().join(format!("zwork-pf-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_file_path(&dir, "a.pdf"), dir.join("a.pdf"));
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        assert_eq!(free_file_path(&dir, "a.pdf"), dir.join("a (2).pdf"));
        std::fs::write(dir.join("a (2).pdf"), b"x").unwrap();
        assert_eq!(free_file_path(&dir, "a.pdf"), dir.join("a (3).pdf"));
        std::fs::write(dir.join("README"), b"x").unwrap();
        assert_eq!(free_file_path(&dir, "README"), dir.join("README (2)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod party_responder_tests {
    use super::{party_mentions_in, party_responders};
    use serde_json::json;

    #[test]
    fn replies_can_hand_the_turn_to_another_member() {
        let members = vec![
            json!({"id":"m1","name":"Mote 2","paused":false}),
            json!({"id":"m2","name":"Mote","paused":false}),
            json!({"id":"m3","name":"Nova","paused":false}),
            json!({"id":"m4","name":"Tide","paused":true}),
        ];
        // A plain "other mote" call-out reaches the member named Mote.
        assert_eq!(
            party_mentions_in("So, other mote: defend the mainstream.", &members, "m1"),
            vec!["m2"]
        );
        assert_eq!(
            party_mentions_in("Your turn @Nova, what do you think?", &members, "m1"),
            vec!["m3"]
        );
        assert!(party_mentions_in("@Nova agrees, but @Mote 2 is wrong", &members, "m3").contains(&"m1".to_string()));
        // Paused members and the speaker are never handed the turn.
        assert!(party_mentions_in("@Tide take this one", &members, "m3").is_empty());
        assert!(party_mentions_in("Nova already said that", &members, "m3").is_empty());
        // @all hands to every awake other member.
        assert_eq!(party_mentions_in("@all thoughts?", &members, "m1"), vec!["m2", "m3"]);
    }

    #[test]
    fn pings_target_only_the_named_member_and_undirected_messages_pick_one() {
        let members = vec![
            json!({"id":"m1","name":"Nova","paused":false}),
            json!({"id":"m2","name":"Ember","paused":false}),
            json!({"id":"m3","name":"Tide","paused":true}),
        ];
        let ask = |msg: &str, last: Option<&str>| -> (Vec<String>, bool) {
            let (r, handoffs) = party_responders(&members, msg, last);
            (
                r.into_iter()
                    .filter_map(|m| m["id"].as_str().map(str::to_string))
                    .collect(),
                handoffs,
            )
        };
        // A ping goes only to the pinged mote, with no motor-to-mote hand-offs.
        assert_eq!(ask("hey @ember what's up", None), (vec!["m2".to_string()], false));
        assert_eq!(
            ask("@Nova and @Ember please", None),
            (vec!["m1".to_string(), "m2".to_string()], false)
        );
        assert!(ask("@Tide wake up", None).0.is_empty());
        // @all wakes everyone awake and lets them pass the turn on.
        assert_eq!(
            ask("@all hello", None),
            (vec!["m1".to_string(), "m2".to_string()], true)
        );
        // A plain message gets exactly one responder, rotating after the last speaker.
        assert_eq!(ask("hey everyone", None), (vec!["m1".to_string()], true));
        assert_eq!(ask("hey everyone", Some("m1")), (vec!["m2".to_string()], true));
        assert_eq!(ask("hey everyone", Some("m2")), (vec!["m1".to_string()], true));
    }

    #[test]
    fn undirected_messages_pick_the_best_fit_member_by_focus() {
        let members = vec![
            json!({"id":"m1","name":"Ledger","paused":false,"instructions":"Personal finance, budgeting, stocks and taxes."}),
            json!({"id":"m2","name":"Sage","paused":false,"instructions":"Cooking, recipes, meal planning and kitchen tips."}),
            json!({"id":"m3","name":"Pixel","paused":false,"instructions":"Design, layout and frontend code."}),
        ];
        let pick = |msg: &str, last: Option<&str>| -> Vec<String> {
            let (r, _) = party_responders(&members, msg, last);
            r.into_iter()
                .filter_map(|m| m["id"].as_str().map(str::to_string))
                .collect()
        };
        assert_eq!(pick("what's a quick pasta recipe for dinner?", None), vec!["m2"]);
        assert_eq!(pick("should I put more into my index fund stocks?", None), vec!["m1"]);
        assert_eq!(pick("make this landing page layout cleaner", None), vec!["m3"]);
        // A plain-text name call-out reaches that mote.
        assert_eq!(pick("Pixel what do you think?", None), vec!["m3"]);
        // Nothing matches any focus: rotate after the last speaker.
        assert_eq!(pick("hello there", None), vec!["m1"]);
        assert_eq!(pick("hello there", Some("m1")), vec!["m2"]);
    }
}
