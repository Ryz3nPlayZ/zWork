use serde_json::{json, Value};
use chrono::Utc;
use tokio::sync::{mpsc, oneshot};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::convert::Infallible;
use crate::sync_util::Unpoison;
mod prompts;
mod trace;
mod orientation;
pub mod harness_turn;
pub mod run_state;

use trace::trace as llm_trace;

/// Append one structured correlation record to the agent JSONL log. The
/// per-turn detail (request/tool_call/tool_result/finish/…) is written by
/// `trace::trace`; this wrapper only emits the run-scoped lifecycle events
/// (turn_start, provider_resolved) so a run can be correlated across the
/// frontend request, the SSE stream, and the trace.
fn log_agent_event(chat_id: &str, run_id: &str, event: &str, payload: Value) {
    let record = json!({
        "ts": Utc::now().to_rfc3339(),
        "chat_id": chat_id,
        "run_id": run_id,
        "event": event,
        "payload": payload,
    });
    if let Ok(line) = serde_json::to_string(&record) {
        let path = crate::paths::agent_log_path();
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap_or_else(|_| std::fs::File::create("/dev/null").unwrap());
        use std::io::Write;
        let _ = writeln!(file, "{}", line);
    }
}

/// Map a router-facing model id (as registered in Settings) to the tier alias
/// the zWork Cloud Router serves: `zwork-apex`, or the auto router, which
/// picks the upstream model for each run itself. Retired tier ids and the
/// upstream ids older installs pinned all mean auto; unknown ids fall back to
/// it WITH a log line.
fn router_real_model(model_id: &str) -> String {
    match model_id {
        "zwork-apex" => "zwork-apex",
        "zwork-auto" | "zwork-flash" | "zwork-pro" | "zwork-ultra" | "zwork-ultimate" | "zwork-vision"
        | "deepseek-flash" | "deepseek-v4-flash" | "deepseek/deepseek-v4-flash-0731" | "deepseek-v4-pro"
        | "deepseek-v4.1-flash" | "z-ai/glm-5.3-flash" | "deepseek/deepseek-v4.1-flash" => "zwork-auto",
        other => {
            tracing::warn!("[agent] unknown router model id '{other}' — falling back to zwork-auto");
            "zwork-auto"
        }
    }
    .to_string()
}

/// Classify a provider error message as transient (retryable) or permanent.
///
/// The `ProviderError` event carries only a string message — no HTTP status
/// code — so classification is pattern-based. Transient errors (429 rate
/// limits, 503 service unavailable, connection timeouts) warrant a retry with
/// exponential backoff. Permanent errors (400 bad request, 401 auth failure)
/// should be surfaced to the user, not retried blindly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    /// Retryable: 429, 503, connection errors, timeouts, overloaded.
    Transient,
    /// Not retryable: 400, 401, 403, content filter, malformed request.
    Permanent,
}

/// Does this desktop-tool error message indicate a CuaDriver permission
/// problem (the classic "granted to zWork, not CuaDriver" trap, or the driver
/// being absent/blocked)? Used to decide whether to emit a user-facing
/// `permission_recovery` event alongside the model-facing tool error.
///
/// Matches the telltale phrases produced across the Cua stack:
/// - the empty-AX-tree error (`cua/mod.rs:350-359`: "missing the macOS
///   Accessibility permission", "grant it to CuaDriver"),
/// - the driver spawn/timeout errors (`mcp_client.rs`: "did not respond
///   within 30s", "process exited without responding"),
/// - the Share-Window "No content produced" / Screen-Recording errors.
///
/// It must NOT match on the driver's name alone: every driver error (a stale
/// element index, a missing window, an unverifiable keystroke) mentions
/// "cua-driver", and matching on that showed the user a permission card on
/// ~20 ordinary failures in one run while permissions were granted.
pub(crate) fn is_cuadriver_permission_error(message: &str) -> bool {
    let h = message.to_ascii_lowercase();
    h.contains("missing tcc grant")
        || h.contains("is not granted")
        || h.contains("accessibility permission")
        || h.contains("screen recording permission")
        || h.contains("no content produced")
        || is_cuadriver_down_error(&h)
}

/// The driver process itself is missing, hung or crashed (as opposed to a
/// permission it lacks). Expects a lowercased message.
pub(crate) fn is_cuadriver_down_error(lower: &str) -> bool {
    lower.contains("did not respond within") || lower.contains("process exited without responding")
}

/// Build a ready-to-render user-facing message for the `permission_recovery`
/// event, derived from the model-facing tool error. Returns a short,
/// actionable instruction rather than the raw (often verbose) tool error.
pub(crate) fn cuadriver_recovery_message(tool_error: &str) -> String {
    let h = tool_error.to_ascii_lowercase();
    // The most common case: AX tree came back empty → Accessibility grant is
    // missing on CuaDriver. This phrase is unique to that error.
    if h.contains("accessibility permission") || h.contains("accessibility tree came back empty") {
        return "Desktop automation needs Accessibility permission granted to \
                CuaDriver (not zWork). Open System Settings → Privacy & Security \
                → Accessibility and toggle CuaDriver on, then retry."
            .to_string();
    }
    // Driver is absent or blocked from spawning — usually means it's not
    // installed, or its grants were revoked.
    if h.contains("did not respond within")
        || h.contains("process exited without responding")
        || h.contains("install cuadriver")
    {
        return "CuaDriver.app isn't running. Install it from trycua/cua on \
                GitHub, or if it's installed, grant it Accessibility permission \
                in System Settings → Privacy & Security, then retry."
            .to_string();
    }
    if h.contains("screen recording") {
        return "Desktop capture needs Screen Recording permission granted to \
                CuaDriver (not zWork). Open System Settings → Privacy & Security \
                → Screen Recording and toggle CuaDriver on, then retry."
            .to_string();
    }
    // Generic fallback — still names CuaDriver, which is the key correction.
    "Desktop automation failed — this is almost always a macOS permission \
     issue on CuaDriver.app. In System Settings → Privacy & Security, grant \
     Accessibility (and Screen Recording) to CuaDriver, not zWork, then retry."
        .to_string()
}

/// Convenience wrapper used by tests (production callers always have a `raw`
/// body and use `classify_provider_error_with_raw` directly).
#[allow(dead_code)]
pub fn classify_provider_error(message: &str) -> ErrorClass {
    classify_provider_error_with_raw(message, None)
}

/// Classify with the optional raw response body. The cloud router wraps every
/// per-provider failure as a 502 `router_upstreams_failed: <detail>` envelope —
/// including permanent client errors like a 400 invalid_request_error. The bare
/// `message` ("upstream HTTP 502 Bad Gateway") looks transient, but the wrapped
/// body reveals the real upstream status. This peeks inside that envelope so a
/// 400/401/403 wrapped in a 502 is classified as Permanent (no retry) instead
/// of being pointlessly retried 3× against a doomed malformed request.
pub fn classify_provider_error_with_raw(message: &str, raw: Option<&str>) -> ErrorClass {
    let lower = message.to_ascii_lowercase();
    let raw_lower = raw.unwrap_or("").to_ascii_lowercase();

    // Router-wrapped permanent upstream errors: the envelope is 502, but the
    // embedded body carries a definitive non-retryable status from the actual
    // model provider. Detect these BEFORE the 5xx-transient rules below so
    // they short-circuit to Permanent. (Only inspect when we are actually
    // looking at a router envelope — otherwise 400/401/403 substrings in the
    // top-level message would be transient-classified first.)
    if raw_lower.contains("router_upstreams_failed") {
        if raw_lower.contains("400")
            || raw_lower.contains("invalid_request_error")
            || raw_lower.contains("bad request")
            || raw_lower.contains("401")
            || raw_lower.contains("unauthorized")
            || raw_lower.contains("gateway_access_denied")
            || raw_lower.contains("403")
            || raw_lower.contains("forbidden")
        {
            return ErrorClass::Permanent;
        }
    }

    // Transient: rate limits, service unavailable, connection issues.
    if lower.contains("429")
        || lower.contains("too many requests")
        || lower.contains("rate limit")
        || lower.contains("503")
        || lower.contains("service unavailable")
        || lower.contains("overloaded")
        || lower.contains("connection")
        || lower.contains("timeout")
        || lower.contains("timed out")
        || lower.contains("connect failed")
        || lower.contains("stream read error")
        || lower.contains("temporarily unavailable")
        || lower.contains("try again")
        // 5xx gateway errors are transient: the reverse proxy (nginx,
        // Cloudflare, the zwork_router) couldn't reach a healthy upstream.
        // 502 Bad Gateway is the canonical case — the proxy got an invalid
        // response from the model server, almost always resolves on retry
        // within seconds. 504 Gateway Timeout is the same family. 500 is
        // included too: model servers commonly 500 on a transient internal
        // crash and recover. (400/401/403 below remain permanent.)
        || lower.contains("500")
        || lower.contains("internal server error")
        || lower.contains("502")
        || lower.contains("bad gateway")
        || lower.contains("504")
        || lower.contains("gateway timeout")
    {
        return ErrorClass::Transient;
    }
    // Everything else is permanent: 400 bad request, 401 auth, 403 forbidden,
    // content filter, request_body_too_large, invalid api key, etc.
    ErrorClass::Permanent
}

/// Translate a raw provider error (status line + optional response body) into a
/// message the user can actually act on.
///
/// The streaming layer surfaces errors as a bare `"upstream HTTP 502 Bad
/// Gateway"` — the `raw` body (e.g. the router's `router_upstreams_failed`) is
/// captured separately and, without this helper, never reaches the UI. This
/// recognizes the known router/provider error codes and returns clear text;
/// unknown errors fall through to the original message so nothing is hidden.
pub fn friendly_upstream_error(message: &str, raw: Option<&str>, retries_exhausted: bool) -> String {
    let lower = message.to_ascii_lowercase();
    let raw_lower = raw.unwrap_or("").to_ascii_lowercase();

    // The zWork router wraps EVERY per-provider failure as a 502
    // `router_upstreams_failed: <failures>` — including permanent client-side
    // errors like a 400 invalid_request_error or 401 auth failure. Before
    // claiming "all providers unavailable", inspect the wrapped failure body
    // for a permanent upstream status: if DeepSeek returned 400/401/403, that
    // is the real cause and retrying will not help. The router's 502 envelope
    // is a transport detail, not the user-facing truth.
    if raw_lower.contains("router_upstreams_failed") {
        // Permanent upstream errors embedded inside the router's 502 envelope.
        // Format: `router_upstreams_failed: ProviderName:model 400 {error...}`
        // or `... 401 {error...}` / `... 403 {error...}`.
        if raw_lower.contains("400")
            || raw_lower.contains("invalid_request_error")
            || raw_lower.contains("bad request")
        {
            // Surface the actual provider message — it is specific and
            // actionable (e.g. "messages.4: tool_use ids found without
            // tool_result blocks immediately after"). Trim the router
            // envelope prefix so the user sees the real cause, not the
            // transport wrapper.
            let detail = extract_upstream_detail(raw).unwrap_or_default();
            return format!(
                "The model provider rejected the request as invalid{}{}. {}",
                if retries_exhausted { " after retries" } else { "" },
                if detail.is_empty() { String::new() } else { format!(": {}", detail) },
                "This is a request-shape problem, not a transient outage — retrying won't help. Try starting a new chat or rephrasing."
            );
        }
        if raw_lower.contains("401")
            || raw_lower.contains("unauthorized")
            || raw_lower.contains("gateway_access_denied")
        {
            return "Authentication failed — the model provider rejected the API key. Check your API key in Settings.".to_string();
        }
        if raw_lower.contains("403") || raw_lower.contains("forbidden") {
            return "Access denied by the model provider. Your key may not have access to the requested model.".to_string();
        }

        // Genuine all-upstreams-failed: no permanent status embedded, so this
        // really is a cloud-side outage (every provider returned a transient
        // error or was unreachable).
        let detail = raw
            .map(|r| {
                let t = r.trim();
                if t.is_empty() {
                    String::new()
                } else {
                    format!(" ({t})")
                }
            })
            .unwrap_or_default();
        return format!(
            "All model providers are currently unavailable{}{}. The cloud router \
             reported that every upstream failed. This is usually temporary — \
             please try again in a few minutes.",
            detail,
            if retries_exhausted {
                " after multiple retries"
            } else {
                ""
            }
        );
    }

    // Generic gateway/proxy failures (504 Gateway Timeout, 500 Internal).
    if (lower.contains("504") && !crate::harness::retry::is_provider_limit_error(message))
        || lower.contains("gateway timeout")
    {
        // A billing body's request id can contain "504" by chance; the
        // billing check below handles that case.
        return format!(
            "The model provider timed out responding{}. Please try again.",
            if retries_exhausted { " after multiple retries" } else { "" }
        );
    }

    // zWork's own allowance (the router's 429). Same words as the app's.
    if lower.contains("root_request_quota_exceeded") || raw_lower.contains("root_request_quota_exceeded") {
        return "You've used this period's allowance. It refills over the next few hours; upgrading raises it.".to_string();
    }

    // Out of credit / model not in the plan. z.ai sends this as a 429, so it
    // must be caught before the rate-limit branch or it reads as "wait".
    if crate::harness::retry::is_provider_limit_error(message)
        || raw.is_some_and(crate::harness::retry::is_provider_limit_error)
    {
        let all = match raw {
            Some(r) => format!("{message} {r}"),
            None => message.to_string(),
        };
        let ids = ProviderErrorIds::find(&all);
        // z.ai 1113: since October 2026 a GLM Coding Plan only covers keys
        // made on its Coding Plan page. A standard key bills the account
        // balance, so it fails here even while the plan is active (#188).
        if ids.code.as_deref() == Some("1113") && all.to_ascii_lowercase().contains("resource package") {
            return format!(
                "z.ai says this API key has no GLM Coding Plan quota and no balance to bill. \
                 A Coding Plan only covers keys made under API Keys > Personal Coding Plan \
                 (or Team Coding Plan > My Plan) on z.ai. A standard API key bills your account \
                 balance instead. Make a Coding Plan key there and paste it in Settings > Models, \
                 or add balance on z.ai.{}",
                ids.suffix("z.ai error")
            );
        }
        return format!(
            "The model provider says your account has no credit left for this model \
             (or it isn't in your plan). Add credit or a plan with the provider, or pick \
             another model in Settings.{}",
            ids.suffix("Provider error")
        );
    }

    // 429 rate limit — surfaced as permanent after retries are exhausted.
    if lower.contains("429") || lower.contains("rate limit") || lower.contains("too many requests") {
        return "You've hit the model provider's rate limit. Please wait a moment and try again.".to_string();
    }

    // 401/403 auth — the router key or provider key is rejected.
    if lower.contains("401") || lower.contains("unauthorized") || lower.contains("gateway_access_denied") {
        return "Authentication failed — your model provider key or cloud token was rejected. Check your API key in Settings.".to_string();
    }
    if lower.contains("403") || lower.contains("forbidden") {
        return "Access denied by the model provider. Your key may not have access to the requested model.".to_string();
    }

    // Connection-level failures (DNS, TLS, refused).
    if lower.contains("connect failed") || lower.contains("connection") {
        return format!(
            "Couldn't reach the model provider{}. Check your internet connection and try again.",
            if retries_exhausted { " after multiple retries" } else { "" }
        );
    }

    // Fall through: surface the original message + body if we have one, so
    // nothing is hidden. The original already carries the status code.
    match raw {
        Some(body) if !body.trim().is_empty() && body.trim() != message => {
            format!("{message} — {}", body.trim())
        }
        _ => message.to_string(),
    }
}

/// The provider's own error code and request id, when its error body carries
/// them. They are what the provider's support asks for, so a billing error
/// shows them instead of only the friendly sentence. z.ai answers
/// `{"error":{"code":"1113","message":"[1113][...][<request id>]"},"request_id":"<id>"}`
/// on its Anthropic endpoint and `{"error":{"code":"1113",...}}` on its
/// OpenAI-compatible one.
#[derive(Debug, Default, PartialEq)]
struct ProviderErrorIds {
    code: Option<String>,
    request_id: Option<String>,
}

impl ProviderErrorIds {
    fn find(text: &str) -> Self {
        use std::sync::LazyLock;
        use regex::Regex;
        static CODE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#""code"\s*:\s*"?([A-Za-z0-9_.-]{1,64})"?"#).unwrap());
        static REQUEST_ID: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#""request_id"\s*:\s*"([A-Za-z0-9_.-]{1,128})""#).unwrap());
        // z.ai also folds both into its message: `[1113][text][<request id>]`.
        static BRACKETED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\[(\d{3,6})\]\[[^\]]*\]\[([A-Za-z0-9_-]{8,128})\]").unwrap());
        let bracketed = BRACKETED.captures(text);
        Self {
            code: CODE
                .captures(text)
                .map(|c| c[1].to_string())
                .or_else(|| bracketed.as_ref().map(|c| c[1].to_string())),
            request_id: REQUEST_ID
                .captures(text)
                .map(|c| c[1].to_string())
                .or_else(|| bracketed.as_ref().map(|c| c[2].to_string())),
        }
    }

    /// ` (z.ai error 1113, request id abc)`, or empty when neither is known.
    fn suffix(&self, label: &str) -> String {
        match (&self.code, &self.request_id) {
            (Some(code), Some(id)) => format!(" ({label} {code}, request id {id})"),
            (Some(code), None) => format!(" ({label} {code})"),
            (None, Some(id)) => format!(" (request id {id})"),
            (None, None) => String::new(),
        }
    }
}

/// Extract the human-readable detail from a router-wrapped failure body.
///
/// The router envelope looks like:
///   `router_upstreams_failed: ProviderName:model_id 400 {"error":{"message":"..."}}`
/// The user does not need the `router_upstreams_failed:` prefix or the
/// `ProviderName:model_id 400 ` routing prefix — only the provider's actual
/// error message. This strips the envelope and returns the JSON `message`
/// field when present (the actionable part), falling back to the trimmed body
/// after the prefix when the JSON shape is unexpected.
fn extract_upstream_detail(raw: Option<&str>) -> Option<String> {
    let body = raw?.trim();
    // Strip the `router_upstreams_failed:` envelope prefix.
    let after_prefix = match body.find("router_upstreams_failed:") {
        Some(idx) => body[idx + "router_upstreams_failed:".len()..].trim(),
        None => body,
    };
    // The remaining text is `ProviderName:model_id <status> {json}`. Find the
    // first `{` — everything from there is the provider's JSON error body.
    let json_start = after_prefix.find('{')?;
    let json_str = &after_prefix[json_start..];
    let parsed: serde_json::Value = serde_json::from_str(json_str).ok()?;
    // Anthropic / OpenAI error shape: {"error":{"message":"..."}}
    parsed
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .map(|s| s.to_string())
        .or_else(|| Some(json_str.trim_end_matches('}').to_string()))
}

/// Per-turn note on sidebar documents. It offers the option and never picks a
/// kind for the model: keyword guesses misfired ("photograph" read as a graph
/// and overrode an image request).
pub(crate) const ARTIFACT_NOTE: &str = "A sidebar document (doc, sheet, graph or code) is available when the answer is an editable deliverable the user will keep working on. It is optional: answer in chat when that serves the request better, and use the matching tool for images, files or actions. If you create one, do not wrap it in code fences.";

pub fn approve_gate(gate_id: &str) -> bool {
    run_state::resolve_gate(gate_id, true)
}

pub fn reject_gate(gate_id: &str) -> bool {
    run_state::resolve_gate(gate_id, false)
}

// ── Pending interactive questions (ask_question / ask_user) ──────────────────
// In-flight questions keyed by a unique question id (NOT chat_id), mirroring the
// permission-gate pattern. Tool calls run concurrently as parallel spawned
// tasks, so keying by chat_id alone would let a second ask_question overwrite
// the first's oneshot::Sender — dropping it, misrouting the user's answer, and
// hanging the overwritten question until its 5-minute timeout. Keying by a
// unique id lets concurrent questions coexist; the frontend's single-question
// UX (one `pendingQuestion` per chat) is preserved by `answer_pending_question`
// resolving the most recent question for a chat when no explicit id is given.
fn pending_questions() -> &'static Mutex<HashMap<String, oneshot::Sender<String>>> {
    static INSTANCE: OnceLock<Mutex<HashMap<String, oneshot::Sender<String>>>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Map chat_id → the question id most recently registered for it, so the
/// legacy single-question answer route (no explicit question id) resolves the
/// question the user is actually looking at.
fn current_question_for_chat() -> &'static Mutex<HashMap<String, String>> {
    static INSTANCE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolve a pending question. Called by the /answer-question route.
/// If `question_id` is provided, resolves that specific question; otherwise
/// resolves the most-recently-registered question for the chat (the one the
/// single-question frontend is displaying).
pub fn answer_pending_question(chat_id: &str, answer: &str, question_id: Option<&str>) -> bool {
    let mut map = pending_questions().lock_unpoisoned();
    let key = match question_id {
        Some(qid) => qid.to_string(),
        None => {
            let cur = current_question_for_chat().lock_unpoisoned();
            match cur.get(chat_id) {
                Some(qid) => qid.clone(),
                None => return false,
            }
        }
    };
    if let Some(tx) = map.remove(&key) {
        let _ = tx.send(answer.to_string());
        // Clean up the current-question pointer if it pointed at this one.
        let mut cur = current_question_for_chat().lock_unpoisoned();
        if cur.get(chat_id).map(|s| s.as_str()) == Some(key.as_str()) {
            cur.remove(chat_id);
        }
        true
    } else {
        false
    }
}

/// Register a pending question (called from the tool dispatcher). Returns the
/// generated question id so the caller can emit it in the ask_question SSE
/// event for the frontend to echo back on answer.
pub fn register_pending_question(chat_id: &str, tx: oneshot::Sender<String>) -> String {
    let question_id = format!("q_{}", uuid::Uuid::new_v4().simple());
    {
        let mut map = pending_questions().lock_unpoisoned();
        map.insert(question_id.clone(), tx);
    }
    // Track this as the chat's current question so the legacy answer route
    // (no question_id) resolves it.
    {
        let mut cur = current_question_for_chat().lock_unpoisoned();
        cur.insert(chat_id.to_string(), question_id.clone());
    }
    question_id
}

/// Drop a pending question (e.g. on timeout).
pub fn clear_pending_question(question_id: &str) {
    let mut map = pending_questions().lock_unpoisoned();
    map.remove(question_id);
}

// ── Per-run approved-commands allowlist ──────────────────────────────────────
// When the user approves a run_command (via ask_user_for_permission), the
// normalized command is added here so subsequent identical calls skip the
// destructive gate — mirroring Python's run.approved_commands.
fn approved_commands() -> &'static Mutex<HashMap<String, std::collections::HashSet<String>>> {
    static INSTANCE: OnceLock<Mutex<HashMap<String, std::collections::HashSet<String>>>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Add a command to the per-chat approved list.
pub fn approve_command(chat_id: &str, command: &str) {
    let normalized = normalize_command(command);
    let mut map = approved_commands().lock_unpoisoned();
    map.entry(chat_id.to_string()).or_default().insert(normalized);
}

/// Check whether a command was already approved for this chat.
pub fn is_command_approved(chat_id: &str, command: &str) -> bool {
    let normalized = normalize_command(command);
    let map = approved_commands().lock_unpoisoned();
    map.get(chat_id).map(|set| set.contains(&normalized)).unwrap_or(false)
}

/// Strip a command down to its program + first arg so trivial env-var /
/// whitespace differences don't defeat the allowlist.
fn normalize_command(command: &str) -> String {
    command.trim().split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

/// Clear a chat's approved-commands (called when a run ends).
pub fn clear_approved_commands(chat_id: &str) {
    let mut map = approved_commands().lock_unpoisoned();
    map.remove(chat_id);
}


/// Run one chat turn on the pi harness (`harness_turn`). `extra_system_prompt`
/// is zWork's own note for this turn (the model follows it); `extra_data` is
/// text that quotes the outside world (the model reads it as data only).
#[allow(clippy::too_many_arguments)]
pub fn run_agent_turn(
    chat_id: String,
    run_id: String,
    model_id: String,
    user_message: String,
    attachments: Vec<crate::server::Attachment>,
    project_id: String,
    plan_mode: bool,
    auto_approve: bool,
    artifact_mode: bool,
    web_search_enabled: bool,
    extra_system_prompt: Option<String>,
    extra_data: Option<String>,
    effort: Option<String>,
) -> impl futures_util::Stream<Item = Result<Value, Infallible>> + Send {
    harness_turn::run_agent_turn(
        chat_id, run_id, model_id, user_message, attachments, project_id,
        plan_mode, auto_approve, artifact_mode, web_search_enabled, extra_system_prompt, extra_data, effort,
    )
}

/// Spawn a bounded, READ-ONLY sub-agent for `task` (see
/// `harness_turn::spawn_subagent`).
pub async fn spawn_subagent(
    chat_id: &str,
    parent_run_id: &str,
    task: &str,
    model_id: &str,
    tx: &mpsc::Sender<Value>,
) -> Result<String, String> {
    harness_turn::spawn_subagent(chat_id, parent_run_id, task, model_id, tx).await
}

/// RAII guard that unregisters a chat's run from the watchdog when the agent
/// turn ends (normally or via panic), preventing stale handles.
struct RunGuard(String);
impl Drop for RunGuard {
    fn drop(&mut self) {
        crate::watchdog::unregister_run(&self.0);
        // Clear per-run approved commands so they don't leak into the next run.
        clear_approved_commands(&self.0);
    }
}

/// What the repeated-action guard decides about the next tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepeatVerdict {
    /// Run it.
    Allow,
    /// Don't run it, tell the model why, and let it pick another approach.
    Steer,
    /// Don't run it and end the run: the model ignored the nudge.
    Stop,
}

/// Repeated-action guard.
///
/// The old rule stopped the whole run on the third identical call in a row,
/// even when each call returned something new (re-reading a page that is
/// still loading, checking a download). Now a repeat only counts as stuck
/// when it keeps returning the same result: the first stuck repeat is refused
/// with a note asking for a different approach, and only repeating again
/// after that ends the run. Identical calls with changing results are allowed
/// up to `MAX_IDENTICAL_CALLS` in a row.
pub(crate) struct DoomLoopDetector {
    last_call: Option<(String, Value)>,
    /// Identical calls in a row, counting refused ones.
    repeats: u32,
    /// Hash of the most recent result for `last_call`.
    last_result: Option<u64>,
    /// How many results in a row for `last_call` were identical.
    same_results: u32,
    /// Times this streak has already been refused.
    steered: u32,
}

/// Identical calls returning identical results before the guard steps in.
const STUCK_AFTER_SAME_RESULTS: u32 = 2;
/// Identical calls in a row allowed even when results keep changing.
const MAX_IDENTICAL_CALLS: u32 = 12;

/// Tools where the same call with the same "ok" reply is still progress:
/// pressing Tab three times moves focus three fields, scrolling twice moves
/// the page twice. These only hit the `MAX_IDENTICAL_CALLS` cap.
fn repeat_is_progress(name: &str) -> bool {
    matches!(name, "desktop_key" | "desktop_scroll" | "browser_scroll" | "desktop_wait")
}

impl DoomLoopDetector {
    pub(crate) fn new() -> Self {
        Self { last_call: None, repeats: 0, last_result: None, same_results: 0, steered: 0 }
    }

    fn is_last(&self, name: &str, input: &Value) -> bool {
        matches!(&self.last_call, Some((n, a)) if n == name && a == input)
    }

    /// Record an attempted call and decide whether it may run.
    pub(crate) fn check(&mut self, name: &str, input: &Value) -> RepeatVerdict {
        if self.is_last(name, input) {
            self.repeats += 1;
        } else {
            *self = Self::new();
            self.last_call = Some((name.to_string(), input.clone()));
            self.repeats = 1;
        }
        let stuck = !repeat_is_progress(name)
            && self.repeats > STUCK_AFTER_SAME_RESULTS
            && self.same_results >= STUCK_AFTER_SAME_RESULTS;
        if !stuck && self.repeats <= MAX_IDENTICAL_CALLS {
            return RepeatVerdict::Allow;
        }
        self.steered += 1;
        if self.steered == 1 { RepeatVerdict::Steer } else { RepeatVerdict::Stop }
    }

    /// Record what a call returned, so repeats with new results count as progress.
    pub(crate) fn record_result(&mut self, name: &str, input: &Value, result: &Value, is_error: bool) {
        if !self.is_last(name, input) {
            return;
        }
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        result.to_string().hash(&mut hasher);
        is_error.hash(&mut hasher);
        let h = hasher.finish();
        if self.last_result == Some(h) {
            self.same_results += 1;
        } else {
            self.last_result = Some(h);
            self.same_results = 1;
        }
    }

    /// Note shown to the model when a stuck repeat is refused.
    pub(crate) fn steer_reason(&self) -> String {
        format!(
            "Not run: this exact call already ran {} times in a row and returned the same result each time, \
             so running it again won't change anything. Change the arguments (for example a search query, \
             a different id, or the page_token from the last result), use a different tool, or answer with \
             what you already have.",
            self.repeats.saturating_sub(1)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zai_out_of_credit_429_is_not_called_a_rate_limit() {
        let msg = friendly_upstream_error(
            r#"429 Too Many Requests: {"error":{"code":"1113","message":"Insufficient balance or no resource package. Please recharge."}}"#,
            None,
            true,
        );
        assert!(msg.contains("no GLM Coding Plan quota"), "got: {msg}");
        assert!(msg.contains("Personal Coding Plan"), "got: {msg}");
        assert!(msg.ends_with("(z.ai error 1113)"), "got: {msg}");
        assert!(!msg.contains("rate limit"), "got: {msg}");
        let throttle = friendly_upstream_error("429 Too Many Requests: slow down", None, true);
        assert!(throttle.contains("rate limit"), "got: {throttle}");
    }

    #[test]
    fn zai_1113_names_the_request_id() {
        // The Anthropic-endpoint body from #188 (request id made up).
        let msg = friendly_upstream_error(
            r#"429 Too Many Requests: {"type":"error","error":{"type":"rate_limit_error","code":"1113","message":"[1113][Insufficient balance or no resource package. Please recharge.][2026113000000000abcdef]"},"request_id":"2026113000000000abcdef"}"#,
            None,
            true,
        );
        assert!(msg.ends_with("(z.ai error 1113, request id 2026113000000000abcdef)"), "got: {msg}");
        // A "504" inside the request id is not a gateway timeout.
        let msg = friendly_upstream_error(
            r#"429 Too Many Requests: {"error":{"code":"1113","message":"[1113][Insufficient balance or no resource package. Please recharge.][20261130150412aa]"},"request_id":"20261130150412aa"}"#,
            None,
            true,
        );
        assert!(msg.contains("no GLM Coding Plan quota"), "got: {msg}");
        // Only the bracketed form in the message still yields both.
        let ids = ProviderErrorIds::find("[1113][Insufficient balance or no resource package.][2026113000000000abcdef]");
        assert_eq!(ids.code.as_deref(), Some("1113"));
        assert_eq!(ids.request_id.as_deref(), Some("2026113000000000abcdef"));
    }

    #[test]
    fn other_billing_errors_keep_the_generic_text_with_the_code() {
        let msg = friendly_upstream_error(
            r#"402 Payment Required: {"error":{"code":"insufficient_quota","message":"You exceeded your current quota"}}"#,
            None,
            true,
        );
        assert!(msg.contains("no credit left"), "got: {msg}");
        assert!(msg.ends_with("(Provider error insufficient_quota)"), "got: {msg}");
        // Nothing to quote: no trailing parentheses.
        let bare = friendly_upstream_error("429 Monthly usage limit reached", None, true);
        assert!(bare.ends_with("another model in Settings."), "got: {bare}");
    }
    use serde_json::json;

    #[test]
    fn ordinary_driver_errors_are_not_permission_errors() {
        for msg in [
            "cua-driver: window_not_found for pid 812",
            "CuaDriver: element_index 14 requires snapshot_id",
            "cua-driver type_text: effect unverifiable for web content",
        ] {
            assert!(!is_cuadriver_permission_error(msg), "matched: {msg}");
        }
        for msg in [
            "Missing TCC grant(s) for this process: Accessibility",
            "Screen Recording is NOT granted for this process.",
            "cua-driver did not respond within 30s",
            "CuaDriver couldn't capture this window (\"No content produced\")",
        ] {
            assert!(is_cuadriver_permission_error(msg), "missed: {msg}");
        }
    }

    #[test]
    fn test_classify_provider_error_transient() {
        // Rate limiting / overloaded — the most common transient failure.
        assert_eq!(classify_provider_error("upstream HTTP 429 Too Many Requests"), ErrorClass::Transient);
        assert_eq!(classify_provider_error("rate limit exceeded"), ErrorClass::Transient);
        assert_eq!(classify_provider_error("Too many requests"), ErrorClass::Transient);
        // Service unavailable / 503 — server-side transient.
        assert_eq!(classify_provider_error("upstream HTTP 503"), ErrorClass::Transient);
        assert_eq!(classify_provider_error("The service is overloaded"), ErrorClass::Transient);
        // 5xx gateway errors — proxy couldn't reach a healthy upstream.
        // 502 Bad Gateway is the canonical transient gateway failure.
        assert_eq!(classify_provider_error("upstream HTTP 502 Bad Gateway"), ErrorClass::Transient);
        assert_eq!(classify_provider_error("502 Bad Gateway"), ErrorClass::Transient);
        assert_eq!(classify_provider_error("bad gateway"), ErrorClass::Transient);
        // 504 Gateway Timeout — proxy timed out waiting for upstream.
        assert_eq!(classify_provider_error("upstream HTTP 504 Gateway Timeout"), ErrorClass::Transient);
        // 500 Internal Server Error — transient upstream crash.
        assert_eq!(classify_provider_error("upstream HTTP 500 Internal Server Error"), ErrorClass::Transient);
        // Connection failures — network-level transient.
        assert_eq!(classify_provider_error("upstream connect failed: connection refused"), ErrorClass::Transient);
        assert_eq!(classify_provider_error("stream read error: unexpected EOF"), ErrorClass::Transient);
        // Timeouts.
        assert_eq!(classify_provider_error("request timed out after 300s"), ErrorClass::Transient);
        assert_eq!(classify_provider_error("operation timeout"), ErrorClass::Transient);
        // Retry hints from provider.
        assert_eq!(classify_provider_error("API temporarily unavailable, try again later"), ErrorClass::Transient);
    }

    #[test]
    fn test_classify_provider_error_permanent() {
        // 400 Bad Request — request_body_too_large from vision attachments.
        assert_eq!(classify_provider_error("upstream HTTP 400 Bad Request"), ErrorClass::Permanent);
        assert_eq!(classify_provider_error("request_body_too_large"), ErrorClass::Permanent);
        // 401 Auth — invalid API key.
        assert_eq!(classify_provider_error("upstream HTTP 401 Unauthorized"), ErrorClass::Permanent);
        assert_eq!(
            classify_provider_error("invalid x-api-key"),
            ErrorClass::Permanent
        );
        // 403 Forbidden.
        assert_eq!(classify_provider_error("upstream HTTP 403 Forbidden"), ErrorClass::Permanent);
        // Content filter / refusal.
        assert_eq!(classify_provider_error("content_policy_violation"), ErrorClass::Permanent);
        // Malformed SSE — not transient, retrying the same payload won't help.
        assert_eq!(classify_provider_error("malformed SSE JSON frame"), ErrorClass::Permanent);
        // Tool not found — Composio routing error.
        assert_eq!(
            classify_provider_error("Tool NOTION_FETCH_ALL_BLOCK_CONTENTS not found"),
            ErrorClass::Permanent
        );
    }

    #[test]
    fn test_friendly_upstream_error_router_upstreams_failed() {
        // The actual reported case: 502 + router_upstreams_failed body.
        let msg = friendly_upstream_error(
            "upstream HTTP 502 Bad Gateway",
            Some("router_upstreams_failed: "),
            true,
        );
        assert!(
            msg.contains("All model providers are currently unavailable"),
            "router 502 should be friendly, got: {msg}"
        );
        assert!(
            msg.contains("after multiple retries"),
            "retries_exhausted should be reflected, got: {msg}"
        );
    }

    #[test]
    fn test_friendly_upstream_error_504_timeout() {
        let msg = friendly_upstream_error(
            "upstream HTTP 504 Gateway Timeout",
            None,
            false,
        );
        assert!(msg.contains("timed out"), "504 should mention timeout, got: {msg}");
    }

    #[test]
    fn test_friendly_upstream_error_401_auth() {
        // The 401 gateway_access_denied seen in the trace log.
        let msg = friendly_upstream_error(
            "upstream HTTP 401 Unauthorized",
            Some("gateway_access_denied"),
            false,
        );
        assert!(
            msg.contains("Authentication failed"),
            "401 should be auth-friendly, got: {msg}"
        );
    }

    #[test]
    fn test_friendly_upstream_error_unknown_falls_through() {
        // Unknown errors keep their original message + body so nothing is hidden.
        let msg = friendly_upstream_error(
            "upstream HTTP 418 I'm a teapot",
            Some("short and stout"),
            false,
        );
        assert!(msg.contains("418"), "fallthrough should keep status: {msg}");
        assert!(msg.contains("short and stout"), "fallthrough should keep body: {msg}");
    }

    #[test]
    fn test_classify_router_wrapped_400_is_permanent() {
        // The actual bug: the router wraps DeepSeek's 400 invalid_request_error
        // as a 502 envelope. The bare message ("upstream HTTP 502 Bad Gateway")
        // looks transient, but the wrapped body reveals a permanent 400.
        // This MUST classify as Permanent so we don't retry a doomed request.
        let raw = "router_upstreams_failed: DeepSeek:deepseek-v4-flash 400 \
            {\"error\":{\"message\":\"messages.4: tool_use ids found without \
            tool_result blocks\",\"type\":\"invalid_request_error\"}}";
        assert_eq!(
            classify_provider_error_with_raw("upstream HTTP 502 Bad Gateway", Some(raw)),
            ErrorClass::Permanent,
            "router-wrapped 400 must NOT be retried"
        );
        // Same for router-wrapped 401.
        let raw_401 = "router_upstreams_failed: DeepSeek:deepseek-v4-flash 401 \
            {\"error\":{\"message\":\"invalid api key\",\"type\":\"authentication_error\"}}";
        assert_eq!(
            classify_provider_error_with_raw("upstream HTTP 502 Bad Gateway", Some(raw_401)),
            ErrorClass::Permanent,
            "router-wrapped 401 must NOT be retried"
        );
        // But a router envelope with no permanent status remains transient
        // (e.g. all providers genuinely returned 503/timeout).
        let raw_transient = "router_upstreams_failed: DeepSeek:deepseek-v4-flash unreachable";
        assert_eq!(
            classify_provider_error_with_raw("upstream HTTP 502 Bad Gateway", Some(raw_transient)),
            ErrorClass::Transient,
            "router-wrapped transient failures should still retry"
        );
    }

    #[test]
    fn test_friendly_upstream_error_router_wrapped_400() {
        // The exact error from the bug report: the user should see the real
        // cause (the 400 invalid_request_error), NOT "all providers unavailable".
        let raw = "router_upstreams_failed: DeepSeek:deepseek-v4-flash 400 \
            {\"error\":{\"message\":\"messages.4: `tool_use` ids were found without \
            `tool_result` blocks immediately after: call_00_XeMcWVdzAiMldkyzZIXy5135. \
            Each `tool_use` block must have a corresponding `tool_result` block in \
            the next message.\",\"type\":\"invalid_request_error\",\"param\":null,\
            \"code\":\"invalid_request_error\"}}";
        let msg = friendly_upstream_error("upstream HTTP 502 Bad Gateway", Some(raw), true);
        assert!(
            !msg.contains("All model providers are currently unavailable"),
            "router-wrapped 400 must not claim providers are down, got: {msg}"
        );
        assert!(
            msg.contains("rejected the request as invalid"),
            "router-wrapped 400 should explain it's a request problem, got: {msg}"
        );
        assert!(
            msg.contains("tool_use"),
            "router-wrapped 400 should surface the actual provider message, got: {msg}"
        );
        assert!(
            msg.contains("retrying won't help"),
            "router-wrapped 400 should tell user not to retry, got: {msg}"
        );
    }

    #[test]
    fn test_extract_upstream_detail() {
        // Full envelope with Anthropic-style error JSON.
        let raw = "router_upstreams_failed: DeepSeek:deepseek-v4-flash 400 \
            {\"error\":{\"message\":\"messages.4: tool_use ids missing\",\"type\":\"invalid_request_error\"}}";
        let detail = extract_upstream_detail(Some(raw));
        assert_eq!(
            detail.as_deref(),
            Some("messages.4: tool_use ids missing"),
            "should extract the actionable provider message, got: {detail:?}"
        );
        // Empty envelope.
        assert_eq!(extract_upstream_detail(Some("router_upstreams_failed: ")), None);
        // No envelope prefix at all — fall back to JSON parse of the whole body.
        let raw_no_prefix = "{\"error\":{\"message\":\"bad input\"}}";
        assert_eq!(
            extract_upstream_detail(Some(raw_no_prefix)).as_deref(),
            Some("bad input")
        );
        // Not JSON at all.
        assert_eq!(extract_upstream_detail(Some("not json")), None);
    }

    #[test]
    fn repeats_with_new_results_are_progress() {
        let mut d = DoomLoopDetector::new();
        let call = json!({"ref": "page"});
        for i in 0..MAX_IDENTICAL_CALLS {
            assert_eq!(d.check("browser_snapshot", &call), RepeatVerdict::Allow, "call {i}");
            d.record_result("browser_snapshot", &call, &json!(format!("loading {i}")), false);
        }
        // Past the hard cap even changing results get a nudge, then a stop.
        assert_eq!(d.check("browser_snapshot", &call), RepeatVerdict::Steer);
        assert_eq!(d.check("browser_snapshot", &call), RepeatVerdict::Stop);
    }

    #[test]
    fn same_call_same_result_is_steered_then_stopped() {
        let mut d = DoomLoopDetector::new();
        let call = json!({});
        let inbox = json!({"messages": [1, 2, 3]});
        assert_eq!(d.check("composio__GMAIL_FETCH_EMAILS", &call), RepeatVerdict::Allow);
        d.record_result("composio__GMAIL_FETCH_EMAILS", &call, &inbox, false);
        assert_eq!(d.check("composio__GMAIL_FETCH_EMAILS", &call), RepeatVerdict::Allow);
        d.record_result("composio__GMAIL_FETCH_EMAILS", &call, &inbox, false);
        // Third identical call with the same result: refused, run continues.
        assert_eq!(d.check("composio__GMAIL_FETCH_EMAILS", &call), RepeatVerdict::Steer);
        assert!(d.steer_reason().contains("2 times"));
        // Ignoring the nudge ends the run.
        assert_eq!(d.check("composio__GMAIL_FETCH_EMAILS", &call), RepeatVerdict::Stop);
    }

    #[test]
    fn pressing_the_same_key_again_is_not_stuck() {
        let mut d = DoomLoopDetector::new();
        let tab = json!({"app": "Google Chrome", "keys": "tab"});
        for _ in 0..5 {
            assert_eq!(d.check("desktop_key", &tab), RepeatVerdict::Allow);
            d.record_result("desktop_key", &tab, &json!({"ok": true}), false);
        }
    }

    #[test]
    fn changing_the_call_resets_the_guard() {
        let mut d = DoomLoopDetector::new();
        let a = json!({"path": "a.rs"});
        let b = json!({"path": "b.rs"});
        for _ in 0..2 {
            assert_eq!(d.check("read_file", &a), RepeatVerdict::Allow);
            d.record_result("read_file", &a, &json!("same"), false);
        }
        assert_eq!(d.check("read_file", &a), RepeatVerdict::Steer);
        // The model listens and changes course: back to normal.
        assert_eq!(d.check("read_file", &b), RepeatVerdict::Allow);
        d.record_result("read_file", &b, &json!("other"), false);
        assert_eq!(d.check("read_file", &a), RepeatVerdict::Allow);
        // A result recorded for a different call doesn't count.
        d.record_result("read_file", &b, &json!("other"), false);
        assert_eq!(d.check("read_file", &a), RepeatVerdict::Allow);
    }
}
