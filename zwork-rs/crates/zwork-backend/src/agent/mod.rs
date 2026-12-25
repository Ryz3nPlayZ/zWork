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
/// it WITH a log line. Team-only ids (`zwork-team-*`) pass through: the
/// cloud decides who may use them.
fn router_real_model(model_id: &str) -> String {
    if model_id.starts_with("zwork-team-") {
        return model_id.to_string();
    }
    match model_id {
        "zwork-apex" => "zwork-apex",
        "zwork-free" => "zwork-free",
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
    // The most common case: the accessibility tree came back empty, so the
    // helper is missing Accessibility. This phrase is unique to that error.
    if h.contains("accessibility permission") || h.contains("accessibility tree came back empty") {
        return "To use your Mac's apps, zWork needs Accessibility turned on for \
                \"zWork Desktop Control\". Open Settings → Desktop control in zWork \
                and follow the steps, then try again."
            .to_string();
    }
    // The helper hung or quit, often because a permission is off.
    if h.contains("did not respond within") || h.contains("process exited without responding") {
        return "zWork Desktop Control stopped responding. Check Settings → \
                Desktop control in zWork that both permissions are on, then try \
                again."
            .to_string();
    }
    if h.contains("screen recording") {
        return "To see your screen, zWork needs Screen Recording turned on for \
                \"zWork Desktop Control\". Open Settings → Desktop control in zWork \
                and follow the steps, then try again."
            .to_string();
    }
    "zWork couldn't use your Mac's apps. This is usually a permission that's \
     off: open Settings → Desktop control in zWork, turn on what it asks for, \
     then try again."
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
    if crate::harness::retry::router_refused_for_good(&format!("{message} {}", raw.unwrap_or(""))) {
        return ErrorClass::Permanent;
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
        || lower.contains("ended without")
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

/// Turn a failed model call into words a person can act on: what happened and
/// what to do next. Never the status code, the provider's JSON or router
/// jargon; the raw error stays in the chat's trace for debugging.
pub fn friendly_upstream_error(message: &str, raw: Option<&str>, retries_exhausted: bool) -> String {
    let all = format!("{message} {}", raw.unwrap_or("")).to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| all.contains(w));
    let status = |codes: &[&str]| codes.iter().any(|c| has_status(&all, c));
    let tries = if retries_exhausted { ", even after a few tries" } else { "" };
    // zWork's cloud router failed on its side: the key, the credit and the
    // network are zWork's, not the person's, so those hints don't apply.
    let via_router = all.contains("router_upstreams_failed");

    // The user's own ChatGPT plan (codes from OpenAI and chatgpt.rs).
    if says(&["subscription_sharing_usage_limit_exceeded"]) {
        return "You've reached your ChatGPT plan's usage limit. Check it at \
                https://chatgpt.com/settings/usage, or pick another model."
            .to_string();
    }
    if says(&["subscription_sharing_user_not_eligible"]) {
        return "Your ChatGPT account can't be used in other apps. Pick another model.".to_string();
    }
    if says(&["subscription_sharing_usage_unavailable"]) {
        return "ChatGPT can't check your plan right now. Try again in a few minutes.".to_string();
    }
    if says(&["chatgpt_plan_signed_out"]) {
        return "Your ChatGPT plan was disconnected. Reconnect it in Settings → Models.".to_string();
    }
    // zWork's own allowance (the router's 429). Same words as the app's.
    if says(&["root_request_quota_exceeded"]) {
        return "You've used this period's allowance. It refills over the next few hours; upgrading raises it.".to_string();
    }
    // zWork free never falls back to a billed model; the router says why it
    // couldn't run instead. Before the generic 429/503 "busy" below.
    if says(&["free_daily_limit_reached"]) {
        return "You've used today's free calls. They reset tomorrow. \
                To keep going now, pick zWork, which uses your allowance."
            .to_string();
    }
    // An older cloud that doesn't know zwork-free yet.
    if says(&["unsupported_model: zwork-free"]) {
        return "zWork free isn't available yet. Pick zWork for now.".to_string();
    }
    if says(&["free_models_busy"]) {
        return "The free models are busy right now. Wait a minute and try again, \
                or pick zWork, which uses your allowance."
            .to_string();
    }
    if says(&["free_models_off"]) {
        return "zWork free is turned off right now. Pick zWork instead.".to_string();
    }
    if says(&["free_model_no_images"]) {
        return "zWork free can't look at images. Pick zWork to work with images.".to_string();
    }
    // Team models (the router's 403s for them). Before the generic 403 below.
    if says(&["team_access_required"]) {
        return "Your account doesn't have team access. Pick another model.".to_string();
    }
    if says(&["team_disclosure_required"]) {
        return "Pick this team model again and accept its notice to use it.".to_string();
    }
    if says(&["team_models_off"]) {
        return "Team models are turned off right now. Pick another model.".to_string();
    }
    // Every provider behind zWork's router turned the request down the same
    // way. Say what broke and that it's zWork's to fix, not the person's.
    use crate::harness::retry::{router_account_problem, RouterAccountProblem};
    match router_account_problem(&all) {
        Some(RouterAccountProblem::Credit) => {
            return "zWork's AI service has run out of credit. That's a problem on zWork's side, not something you did. \
                    Try again later, or pick your own model in Settings → Models to keep going now."
                .to_string();
        }
        Some(RouterAccountProblem::Key) => {
            return "zWork's AI service turned down zWork's account. That's a problem on zWork's side, not something you did. \
                    Try again later, or pick your own model in Settings → Models to keep going now."
                .to_string();
        }
        None => {}
    }
    if let Some(failures) = crate::harness::retry::router_failures(&all).filter(|f| !f.is_empty()) {
        let every = |codes: &[u16]| failures.iter().all(|s| s.is_some_and(|c| codes.contains(&c)));
        if every(&[404]) || (every(&[400, 404]) && says(&["no endpoints found"])) {
            return "zWork's model for this task isn't available right now. That's on zWork's side, not yours. \
                    Pick another model in Settings → Models for now."
                .to_string();
        }
        if failures.iter().all(Option::is_none) {
            return format!("zWork couldn't reach its AI providers{tries}. Try again in a few minutes, or pick another model in Settings → Models.");
        }
    }
    // z.ai's 1113: no plan quota for this key and model, and no balance.
    // Since October 2026 a GLM Coding Plan only covers keys made on its
    // Coding Plan page; a standard key bills the account balance (#188).
    if !via_router && has_status(&all, "1113") && says(&["no resource package"]) {
        return "z.ai says this key has no GLM Coding Plan quota for this model and no balance to bill. A Coding Plan \
                only covers keys made under API Keys → Personal Coding Plan (or Team Coding Plan → My Plan) on z.ai, \
                and only the plan's models. Use such a key in Settings → Models, pick a model in the plan, or add \
                balance on z.ai."
            .to_string();
    }
    // Out of credit. z.ai sends this as a 429, so it must come before "busy".
    if !via_router && crate::harness::retry::is_provider_limit_error(&all) {
        return "Your account with this AI service is out of credit, or this model isn't in your plan. \
                Add credit with the service, or pick another model in Settings → Models."
            .to_string();
    }
    if says(&["gateway_access_denied", "not_signed_in"]) {
        return "Your session expired. Sign in again.".to_string();
    }
    // The router wraps a provider's 400/401/403 in its own 502, so these come
    // before the "having trouble" fallback below.
    if !via_router && (status(&["401"]) || says(&["unauthorized", "invalid api key", "invalid_api_key", "authentication"])) {
        return "The AI service didn't accept your key. Check it in Settings → Models.".to_string();
    }
    if !via_router && (status(&["403"]) || says(&["forbidden", "permission_denied"])) {
        return "Your key or plan doesn't include this model. Pick another model in Settings → Models.".to_string();
    }
    if status(&["413"]) || says(&["context_length", "context length", "maximum context", "prompt is too long", "too_large"]) {
        return "This chat has grown too long for the model. Start a new chat to keep going.".to_string();
    }
    if !via_router && (status(&["404"]) || says(&["model_not_found", "model not found", "does not exist", "no endpoints found"])) {
        return "The AI service doesn't know this model. Check the model name in Settings → Models, or pick another model."
            .to_string();
    }
    if status(&["400", "422"]) || says(&["bad request", "invalid_request"]) {
        return "The AI service couldn't handle this message. Try again, and if it keeps happening, start a new chat \
                or pick another model."
            .to_string();
    }
    // The server named a wait longer than zWork sits through (see retry_wait_ms).
    if let Some(secs) = crate::harness::retry::server_wait_secs(message).filter(|s| *s > 60) {
        let mins = secs.div_ceil(60);
        let wait = if mins < 120 { format!("{mins} minutes") } else { format!("{} hours", mins.div_ceil(60)) };
        return format!("The AI service asked to wait {wait} before the next try. Try again then, or pick another model in Settings → Models.");
    }
    if status(&["429", "503", "529"])
        || says(&["rate limit", "rate_limit", "too many requests", "overloaded", "high demand", "unavailable", "retry delay"])
    {
        return format!("The AI service is busy right now{tries}. Wait a minute, then try again.");
    }
    if status(&["504"]) || says(&["timed out", "timeout"]) {
        return format!("The AI service took too long to answer{tries}. Try again in a moment.");
    }
    if says(&["ended without", "stream ended", "finish_reason: error"]) {
        return format!("The AI service stopped partway through its reply{tries}. Try again in a moment, or pick another model in Settings → Models.");
    }
    if !via_router && says(&["connect", "error sending request", "dns", "network"]) {
        return "zWork couldn't reach the AI service. Check your internet connection, then try again.".to_string();
    }
    format!("The AI service ran into a problem{tries}. Try again in a few minutes, or pick another model in Settings → Models.")
}

/// Whether `code` appears on its own in `text`, not inside a longer number or
/// id ("4000 tokens", "req_4291").
fn has_status(text: &str, code: &str) -> bool {
    let edge = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(code)
        .any(|(i, _)| edge(text[..i].chars().next_back()) && edge(text[i + code.len()..].chars().next()))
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

/// Show a question card in the chat and wait for the answer. `None` when
/// nobody answered within `wait`, or the chat's stream is gone. Dropping the
/// future (the run was stopped) withdraws the question.
pub async fn ask_user(chat_id: &str, tx: &mpsc::Sender<Value>, question: String, options: Vec<String>, wait: std::time::Duration) -> Option<String> {
    struct Withdraw(String);
    impl Drop for Withdraw {
        fn drop(&mut self) {
            clear_pending_question(&self.0);
        }
    }
    let (qtx, qrx) = oneshot::channel::<String>();
    let question_id = register_pending_question(chat_id, qtx);
    let _withdraw = Withdraw(question_id.clone());
    tx.send(json!({
        "type": "ask_question",
        "chat_id": chat_id,
        "question_id": question_id,
        "question": question,
        "options": options,
    }))
    .await
    .ok()?;
    tokio::time::timeout(wait, qrx).await.ok()?.ok()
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
    group: Option<crate::crewgroup::GroupTurn>,
) -> impl futures_util::Stream<Item = Result<Value, Infallible>> + Send {
    harness_turn::run_agent_turn(
        chat_id, run_id, model_id, user_message, attachments, project_id,
        plan_mode, auto_approve, artifact_mode, web_search_enabled, extra_system_prompt, extra_data, effort, group,
    )
}

/// Spawn a sub-agent for `task` (see `harness_turn::spawn_subagent`). `title`
/// is the short display name shown in the UI (empty = derived from the task).
pub async fn spawn_subagent(
    chat_id: &str,
    parent_run_id: &str,
    task: &str,
    title: &str,
    model_id: &str,
    tx: &mpsc::Sender<Value>,
    stop: crate::harness::types::AbortSignal,
) -> Result<String, String> {
    harness_turn::spawn_subagent(chat_id, parent_run_id, task, title, model_id, tx, stop).await
}

/// RAII guard that unregisters a chat's run from the watchdog when the agent
/// turn ends (normally, via panic, or aborted by Stop or the scheduler's
/// timeout), preventing stale handles, and stops the turn's sub-agents.
struct RunGuard(String, crate::harness::types::AbortSignal);
impl Drop for RunGuard {
    fn drop(&mut self) {
        self.1.abort();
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

    /// Real failures as the providers and the router send them. Each must read
    /// as plain words with a next step: no status code, JSON or router jargon.
    #[test]
    fn provider_errors_read_as_plain_words() {
        let router_400 = "502 Bad Gateway: router_upstreams_failed: DeepSeek:deepseek-v4-flash 400 \
            {\"error\":{\"message\":\"messages.4: `tool_use` ids were found without `tool_result` blocks\",\
            \"type\":\"invalid_request_error\"}}";
        let cases: &[(&str, Option<&str>, &str)] = &[
            (router_400, None, "couldn't handle this message"),
            ("upstream HTTP 502 Bad Gateway", Some("router_upstreams_failed: DeepSeek:deepseek-v4-flash 400 {\"error\":{}}"), "couldn't handle this message"),
            ("502 Bad Gateway: router_upstreams_failed: DeepSeek:deepseek-v4-flash unreachable", None, "couldn't reach its AI providers"),
            ("upstream HTTP 502 Bad Gateway", Some("router_upstreams_failed: "), "ran into a problem"),
            ("upstream HTTP 401 Unauthorized", Some("gateway_access_denied"), "Sign in again"),
            ("401 Unauthorized: {\"error\":{\"message\":\"Incorrect API key provided\",\"type\":\"invalid_request_error\"}}", None, "didn't accept your key"),
            ("403 Forbidden: {\"error\":{\"message\":\"not allowed\"}}", None, "doesn't include this model"),
            ("upstream HTTP 403 Forbidden", Some("team_access_required"), "doesn't have team access"),
            ("upstream HTTP 403 Forbidden", Some("team_disclosure_required"), "accept its notice"),
            ("upstream HTTP 403 Forbidden", Some("team_models_off"), "turned off right now"),
            ("upstream HTTP 429 Too Many Requests", Some("free_daily_limit_reached"), "today's free calls"),
            ("upstream HTTP 400 Bad Request", Some("unsupported_model: zwork-free"), "isn't available yet"),
            ("upstream HTTP 503 Service Unavailable", Some("free_models_busy"), "free models are busy"),
            ("upstream HTTP 503 Service Unavailable", Some("free_models_off"), "zWork free is turned off"),
            ("upstream HTTP 400 Bad Request", Some("free_model_no_images"), "can't look at images"),
            ("429 Too Many Requests: {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\"}}", None, "busy"),
            ("529 {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}", None, "busy"),
            (r#"429 Too Many Requests: {"error":{"code":"1113","message":"Insufficient balance or no resource package. Please recharge."}}"#, None, "Personal Coding Plan"),
            // z.ai's Anthropic endpoint; a "504" inside the request id is not a timeout.
            (r#"429 Too Many Requests: {"type":"error","error":{"type":"rate_limit_error","code":"1113","message":"[1113][Insufficient balance or no resource package. Please recharge.][20261130150412aa]"},"request_id":"20261130150412aa"}"#, None, "no GLM Coding Plan quota"),
            (r#"402 Payment Required: {"error":{"code":"insufficient_quota","message":"You exceeded your current quota"}}"#, None, "out of credit"),
            ("400 Bad Request: {\"error\":{\"message\":\"This model's maximum context length is 128000 tokens\",\"code\":\"context_length_exceeded\"}}", None, "too long for the model"),
            ("upstream HTTP 504 Gateway Timeout", None, "took too long"),
            ("error sending request for url (https://api.example.com/v1/chat/completions)", None, "internet connection"),
            ("upstream HTTP 418 I'm a teapot", Some("{\"short\":\"and stout\"}"), "ran into a problem"),
            ("Provider stream ended without a terminal event", None, "stopped partway"),
            ("Stream ended without finish_reason", None, "stopped partway"),
            ("Provider finish_reason: error", None, "stopped partway"),
            ("upstream HTTP 500 Internal Server Error", None, "ran into a problem"),
            (r#"404 Not Found: {"error":{"message":"The model `gpt-9-ultra` does not exist","code":"model_not_found"}}"#, None, "doesn't know this model"),
            ("upstream HTTP 502 Bad Gateway", Some(r#"router_upstreams_failed: OpenRouter:z-ai/glm-5.3-flash:floor 404 Not Found {"error":{"message":"No endpoints found that support tool use."}} | OpenRouter:deepseek/deepseek-v4 404 Not Found {}"#), "isn't available right now"),
            ("upstream HTTP 502 Bad Gateway", Some("router_upstreams_failed: OpenRouter:a unreachable: error sending request | OpenRouter:b unreachable: dns error"), "couldn't reach its AI providers"),
            // A newer cloud names the account problem up front.
            ("upstream HTTP 502 Bad Gateway", Some(r#"{"error":"router_out_of_credit; router_upstreams_failed: OpenRouter:a 402 {}"}"#), "run out of credit"),
            ("upstream HTTP 502 Bad Gateway", Some(r#"{"error":"router_key_rejected; router_upstreams_failed: OpenRouter:a 401 {}"}"#), "not something you did"),
        ];
        for (message, raw, want) in cases {
            let got = friendly_upstream_error(message, *raw, false);
            assert!(got.contains(want), "{message} -> {got}");
            assert!(!got.contains('{') && !got.contains("router") && !got.contains("upstream") && !got.contains("invalid_request"), "jargon in: {got}");
            assert!(!got.split(|c: char| !c.is_ascii_digit()).any(|n| n.len() == 3), "status code in: {got}");
        }
        assert!(friendly_upstream_error("503 Service Unavailable", None, true).contains("after a few tries"));
    }

    /// When zWork's own router fails, the person isn't told to check their key,
    /// credit or internet: none of those are theirs to fix.
    #[test]
    fn router_failures_are_not_blamed_on_the_person() {
        let cases: &[(&str, &str)] = &[
            ("OpenRouter:z-ai/glm-4.7-flash unreachable: error sending request for url (https://openrouter.ai/api/v1/chat/completions)", "couldn't reach its AI providers"),
            (r#"DeepSeek:deepseek-v4-flash 402 Payment Required {"error":{"message":"Insufficient Balance"}}"#, "zWork's side"),
            (r#"DeepSeek:deepseek-v4-flash 401 Unauthorized {"error":{"message":"invalid api key","type":"authentication_error"}}"#, "zWork's side"),
            (r#"OpenRouter:z-ai/glm-4.7-flash 403 Forbidden {"error":{"message":"forbidden"}}"#, "zWork's side"),
            (r#"OpenRouter:z-ai/glm-4.7-flash 404 Not Found {"error":{"message":"No endpoints found"}}"#, "zWork's side"),
            // One 402 means the shared account is empty, whatever the others said.
            (r#"OpenRouter:a 402 {"error":{"message":"Insufficient Balance"}} | OpenRouter:b 429 {"error":{"message":"Rate limit exceeded"}}"#, "run out of credit"),
            (r#"OpenRouter:a 402 {} | OpenRouter:b unreachable: timeout"#, "run out of credit"),
            (r#"OpenRouter:a 401 {"error":{"message":"User not found."}} | OpenRouter:b 404 {}"#, "turned down zWork's account"),
            (r#"OpenRouter:a 404 {} | OpenRouter:b 500 Internal Server Error {}"#, "ran into a problem"),
        ];
        for (failures, want) in cases {
            let raw = format!("router_upstreams_failed: {failures}");
            let got = friendly_upstream_error("upstream HTTP 502 Bad Gateway", Some(&raw), false);
            assert!(got.contains(want), "{failures} -> {got}");
            for blame in ["internet", "your credit", "Add credit", "your key", "Check"] {
                assert!(!got.contains(blame), "{failures} -> {got}");
            }
        }
    }

    #[test]
    fn status_codes_count_only_on_their_own() {
        assert!(has_status("http 400 bad request", "400"));
        assert!(has_status("deepseek:model 400 {", "400"));
        assert!(!has_status("used 4000 tokens", "400"));
        assert!(!has_status("req_4291abc", "429"));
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
        // Every provider says the model is gone: retrying won't bring it back.
        let raw_404 = "router_upstreams_failed: OpenRouter:a 404 Not Found {} | OpenRouter:b 402 Payment Required {}";
        assert_eq!(classify_provider_error_with_raw("upstream HTTP 502 Bad Gateway", Some(raw_404)), ErrorClass::Permanent);
        // One provider busy or down: worth another try.
        let raw_mixed = "router_upstreams_failed: OpenRouter:a 404 Not Found {} | OpenRouter:b 429 Too Many Requests {}";
        assert_eq!(classify_provider_error_with_raw("upstream HTTP 502 Bad Gateway", Some(raw_mixed)), ErrorClass::Transient);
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
