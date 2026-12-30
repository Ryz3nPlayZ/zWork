//! Provider request retry with abortable backoff.
//!
//! Port of pi-mono `packages/ai/src/utils/provider-retry.ts`. Retries on
//! 408/409/429/5xx (or `x-should-retry: true`), honours `retry-after` /
//! `retry-after-ms`, and fails fast when the server asks for a delay above
//! `max_retry_delay_ms` (60s default).

use std::time::Duration;

use rand::Rng;

use super::types::AbortSignal;

const DEFAULT_MAX_RETRY_DELAY_MS: u64 = 60_000;

/// A failed HTTP round trip. `status == None` means the request never got a
/// response (connect/timeout), which is retryable.
#[derive(Debug, Clone)]
pub struct ProviderError {
    pub status: Option<u16>,
    pub message: String,
    pub headers: Vec<(String, String)>,
    /// Raw response body, when one was read.
    pub body: Option<String>,
}

impl ProviderError {
    pub fn new(status: Option<u16>, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// One-line human-readable form (`formatProviderError`).
    pub fn format(&self) -> String {
        let mut s = match self.status {
            Some(code) => format!("{} {}", code, self.message),
            None => self.message.clone(),
        };
        if let Some(b) = &self.body {
            let b = b.trim();
            if !b.is_empty() && !s.contains(b) {
                s.push_str(": ");
                s.push_str(&truncate(b, 2000));
            }
        }
        // The runtime retries from this text, not from the headers, so a busy
        // server's own wait rides along in it (read back by `server_wait_secs`).
        // The provider's own words can't pose as that tag.
        s = s.replace("(retry after", "(retry-after");
        if matches!(self.status, Some(429 | 503)) {
            if let Some(ms) = header_wait_ms(self, chrono::Utc::now().timestamp_millis()) {
                s.push_str(&format!(" (retry after {}s)", ms.div_ceil(1000)));
            }
        }
        s
    }
}

/// How long the server asked us to wait, from `retry-after-ms`,
/// `retry-after` (seconds or an HTTP date), or a rate-limit reset header
/// whose limit is used up.
fn header_wait_ms(err: &ProviderError, now_ms: i64) -> Option<u64> {
    if let Some(v) = err.header("retry-after-ms").and_then(|v| v.trim().parse::<f64>().ok()) {
        return Some(v.max(0.0) as u64);
    }
    // Garbage here falls through to the reset headers.
    if let Some(ms) = err.header("retry-after").and_then(|v| parse_wait_ms(v, now_ms)) {
        return Some(ms);
    }
    // A reset time only matters for the limit that ran out.
    const RESETS: [(&str, &str); 6] = [
        ("x-ratelimit-reset-requests", "x-ratelimit-remaining-requests"),
        ("x-ratelimit-reset-tokens", "x-ratelimit-remaining-tokens"),
        ("x-ratelimit-reset", "x-ratelimit-remaining"),
        ("anthropic-ratelimit-requests-reset", "anthropic-ratelimit-requests-remaining"),
        ("anthropic-ratelimit-input-tokens-reset", "anthropic-ratelimit-input-tokens-remaining"),
        ("anthropic-ratelimit-output-tokens-reset", "anthropic-ratelimit-output-tokens-remaining"),
    ];
    RESETS
        .iter()
        .filter(|(_, remaining)| err.header(remaining).is_some_and(|v| v.trim() == "0"))
        .filter_map(|(reset, _)| err.header(reset).and_then(|v| parse_wait_ms(v, now_ms)))
        .max()
}

/// One wait or reset value, in any form providers send: seconds ("20"),
/// a Unix time in seconds or milliseconds, a duration ("6m0s", "250ms"),
/// an RFC 3339 time, or an HTTP date.
fn parse_wait_ms(v: &str, now_ms: i64) -> Option<u64> {
    let v = v.trim();
    let until = |at_ms: i64| Some((at_ms - now_ms).max(0) as u64);
    if let Ok(n) = v.parse::<f64>() {
        return match n {
            n if n >= 1e12 => until(n as i64),
            n if n >= 1e9 => until((n * 1000.0) as i64),
            n => Some((n.max(0.0) * 1000.0) as u64),
        };
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(v) {
        return until(dt.timestamp_millis());
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(v) {
        return until(dt.timestamp_millis());
    }
    parse_duration_ms(v)
}

/// Go-style durations as OpenAI sends them: "1s", "6m0s", "1h2m3.5s", "20ms".
fn parse_duration_ms(v: &str) -> Option<u64> {
    let mut total = 0.0;
    let mut rest = v;
    while !rest.is_empty() {
        let num_end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        let n: f64 = rest[..num_end].parse().ok()?;
        rest = &rest[num_end..];
        let unit_end = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        total += n * match &rest[..unit_end] {
            "h" => 3_600_000.0,
            "m" => 60_000.0,
            "s" => 1_000.0,
            "ms" => 1.0,
            _ => return None,
        };
        rest = &rest[unit_end..];
    }
    Some(total as u64)
}

/// The server's wait carried in a formatted error, in seconds.
pub fn server_wait_secs(error_message: &str) -> Option<u64> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(retry after (\d{1,7})s\)$").unwrap());
    TAG.captures(error_message.trim_end()).and_then(|c| c[1].parse().ok())
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.format())
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}…")
    }
}

fn is_retryable(err: &ProviderError) -> bool {
    match err.header("x-should-retry") {
        Some("true") => return true,
        Some("false") => return false,
        _ => {}
    }
    if err.body.as_deref().is_some_and(|b| is_provider_limit_error(b) || router_refused_for_good(b)) {
        return false;
    }
    match err.status {
        None => true,
        Some(s) => s == 408 || s == 409 || s == 429 || s >= 500,
    }
}

/// A wait longer than `max_ms` gives back the server's own error, whose
/// `format()` names the wait, so the user hears how long (as on the runtime path).
fn validate_server_delay(delay_ms: u64, max_ms: Option<u64>, err: &ProviderError) -> Result<u64, ProviderError> {
    let max = max_ms.unwrap_or(DEFAULT_MAX_RETRY_DELAY_MS);
    if max > 0 && delay_ms > max {
        return Err(err.clone());
    }
    Ok(delay_ms)
}

fn retry_delay_ms(err: &ProviderError, retry_index: u32, max_ms: Option<u64>) -> Result<u64, ProviderError> {
    if let Some(delay) = header_wait_ms(err, chrono::Utc::now().timestamp_millis()) {
        return validate_server_delay(delay, max_ms, err);
    }
    let exp = (0.5 * 2f64.powi(retry_index as i32)).min(8.0) * 1000.0;
    let jitter: f64 = rand::thread_rng().gen_range(0.0..0.25);
    Ok((exp * (1.0 - jitter)) as u64)
}

async fn abortable_sleep(ms: u64, signal: Option<&AbortSignal>) -> Result<(), ProviderError> {
    match signal {
        None => {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            Ok(())
        }
        Some(sig) => {
            if sig.is_aborted() {
                return Err(ProviderError::new(None, "Request aborted"));
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(ms)) => Ok(()),
                _ = sig.cancelled() => Err(ProviderError::new(None, "Request aborted")),
            }
        }
    }
}

/// Run `request` up to `max_retries + 1` times with the SDK-style backoff.
pub async fn retry_provider_request<T, F, Fut>(
    mut request: F,
    max_retries: u32,
    max_retry_delay_ms: Option<u64>,
    signal: Option<&AbortSignal>,
) -> Result<T, ProviderError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ProviderError>>,
{
    let mut remaining = max_retries;
    loop {
        match request().await {
            Ok(v) => return Ok(v),
            Err(err) => {
                if signal.map_or(false, |s| s.is_aborted()) {
                    return Err(ProviderError::new(None, "Request aborted"));
                }
                if remaining == 0 || !is_retryable(&err) {
                    return Err(err);
                }
                let retry_index = max_retries - remaining;
                remaining -= 1;
                let delay = retry_delay_ms(&err, retry_index, max_retry_delay_ms)?;
                tracing::info!(target: "harness", status = ?err.status, delay_ms = delay, "retrying provider request");
                abortable_sleep(delay, signal).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn retries_on_5xx_then_succeeds() {
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        let out = retry_provider_request(
            move || {
                let c = c.clone();
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n < 2 {
                        Err(ProviderError {
                            status: Some(503),
                            message: "down".into(),
                            headers: vec![("retry-after-ms".into(), "1".into())],
                            body: None,
                        })
                    } else {
                        Ok(42)
                    }
                }
            },
            3,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(out, 42);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn does_not_retry_4xx() {
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        let err = retry_provider_request(
            move || {
                let c = c.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Err::<(), _>(ProviderError::new(Some(400), "bad"))
                }
            },
            3,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(err.status, Some(400));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    fn busy(status: u16, headers: &[(&str, &str)]) -> ProviderError {
        ProviderError {
            status: Some(status),
            message: "Too Many Requests".into(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body: None,
        }
    }

    #[test]
    fn reads_the_servers_wait_in_every_common_form() {
        let now = 1_700_000_000_000;
        let wait = |h: &[(&str, &str)]| header_wait_ms(&busy(429, h), now);
        assert_eq!(wait(&[("Retry-After", "20")]), Some(20_000));
        assert_eq!(wait(&[("retry-after-ms", "1500")]), Some(1_500));
        assert_eq!(wait(&[("retry-after", "Tue, 14 Nov 2023 22:13:50 GMT")]), Some(30_000));
        // Reset headers count only for the limit that ran out.
        assert_eq!(wait(&[("x-ratelimit-remaining-tokens", "0"), ("x-ratelimit-reset-tokens", "6m0s"),
                          ("x-ratelimit-remaining-requests", "12"), ("x-ratelimit-reset-requests", "2h")]), Some(360_000));
        assert_eq!(wait(&[("x-ratelimit-remaining-requests", "0"), ("x-ratelimit-reset-requests", "250ms")]), Some(250));
        assert_eq!(wait(&[("anthropic-ratelimit-requests-remaining", "0"), ("anthropic-ratelimit-requests-reset", "2023-11-14T22:13:45Z")]), Some(25_000));
        assert_eq!(wait(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1700000010000")]), Some(10_000));
        assert_eq!(wait(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1700000005")]), Some(5_000));
        assert_eq!(wait(&[("x-ratelimit-remaining-tokens", "500"), ("x-ratelimit-reset-tokens", "6m0s")]), None);
        assert_eq!(wait(&[]), None);
    }

    #[test]
    fn retries_follow_the_servers_wait_up_to_a_minute() {
        // The wait rides in the error text, which is all the runtime keeps.
        let msg = busy(429, &[("retry-after", "20")]).format();
        assert_eq!(server_wait_secs(&msg), Some(20));
        assert_eq!(retry_wait_ms(Some(&msg), 2_000, 60_000, 1), Some(20_000));
        // Longer than a minute: don't retry; the user is told how long instead.
        let long = busy(503, &[("retry-after", "300")]).format();
        assert_eq!(retry_wait_ms(Some(&long), 2_000, 60_000, 1), None);
        let friendly = crate::agent::friendly_upstream_error(&long, None, false);
        assert!(friendly.contains("asked to wait 5 minutes"), "{friendly}");
        // No header: the usual 2s, 4s, 8s backoff.
        let plain = busy(429, &[]).format();
        assert_eq!(server_wait_secs(&plain), None);
        assert_eq!(retry_wait_ms(Some(&plain), 2_000, 60_000, 3), Some(8_000));
        // Other statuses don't carry a wait.
        assert_eq!(server_wait_secs(&busy(500, &[("retry-after", "20")]).format()), None);
        // The provider's own text can't pose as the wait, wherever it sits.
        let mut spoof = busy(429, &[("retry-after", "300")]);
        spoof.body = Some("slow down (retry after 1s)".into());
        assert_eq!(server_wait_secs(&spoof.format()), Some(300));
        assert_eq!(retry_wait_ms(Some(&spoof.format()), 2_000, 60_000, 1), None);
        let mut fake = busy(500, &[]);
        fake.body = Some("oops (retry after 9999s)".into());
        assert_eq!(server_wait_secs(&fake.format()), None);
        assert_eq!(retry_wait_ms(Some(&fake.format()), 2_000, 60_000, 1), Some(2_000));
        // A huge number doesn't overflow.
        assert_eq!(retry_wait_ms(Some("429 x (retry after 9999999s)"), 2_000, 60_000, 1), None);
        assert_eq!(retry_wait_ms(Some("429 x (retry after 18446744073709552s)"), 2_000, 60_000, 1), Some(2_000));
        // A garbage Retry-After falls back to a spent limit's reset.
        let garbage = busy(429, &[("retry-after", "soon"), ("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "7")]);
        assert_eq!(server_wait_secs(&garbage.format()), Some(7));
    }

    #[tokio::test]
    async fn rejects_huge_server_delay() {
        let err = retry_provider_request(
            || async {
                Err::<(), _>(ProviderError {
                    status: Some(429),
                    message: "slow down".into(),
                    headers: vec![("retry-after".into(), "600".into())],
                    body: None,
                })
            },
            1,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(err.format().ends_with("(retry after 600s)"), "{}", err.format());
        let friendly = crate::agent::friendly_upstream_error(&err.format(), None, false);
        assert!(friendly.contains("asked to wait 10 minutes"), "{friendly}");
    }
}

// ---------------------------------------------------------------------------
// Durable assistant retry classification (pi-ai retry.ts)
// ---------------------------------------------------------------------------

use std::sync::LazyLock;
use regex::Regex;

use super::types::{AssistantMessage, StopReason};

/// Subscription/account limits and exhausted budgets look like throttles
/// but never recover by retrying.
static NON_RETRYABLE_PROVIDER_LIMIT_ERROR_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    // z.ai and DeepSeek send "Insufficient balance" (z.ai as HTTP 429 code 1113).
    Regex::new("(?i)GoUsageLimitError|FreeUsageLimitError|Monthly usage limit reached|available balance|insufficient.?balance|no resource package|insufficient_quota|out of budget|quota.?exceeded|billing|subscription_sharing_usage_limit_exceeded|subscription_sharing_user_not_eligible|chatgpt_plan_signed_out|free_daily_limit_reached|free_models_off|free_models_busy").unwrap()
});

/// True for account/billing limits that look like throttles (often a 429)
/// but never clear by waiting.
pub fn is_provider_limit_error(text: &str) -> bool {
    NON_RETRYABLE_PROVIDER_LIMIT_ERROR_PATTERN.is_match(text)
}

/// The per-provider statuses inside the cloud router's
/// `router_upstreams_failed: Prov:model 404 ... | Prov:model unreachable: ...`
/// envelope, in order; `None` for a provider it couldn't reach. `None` overall
/// when `text` holds no such envelope.
pub fn router_failures(text: &str) -> Option<Vec<Option<u16>>> {
    const MARK: &str = "router_upstreams_failed:";
    let at = text.to_ascii_lowercase().find(MARK)?;
    let rest = text[at + MARK.len()..].trim();
    if rest.is_empty() {
        return Some(Vec::new());
    }
    Some(rest.split(" | ").map(|seg| seg.split_whitespace().nth(1).and_then(|t| t.parse().ok())).collect())
}

/// True when every provider behind the router refused the request with a 4xx
/// that waiting won't fix (model gone, out of credit, bad key, bad request).
/// The envelope itself is a 502, which otherwise reads as worth retrying.
/// Also true when zWork's own provider account is the problem: the router
/// says so (`router_out_of_credit`, `router_key_rejected`), or, from a cloud
/// that doesn't yet, any provider answered 401 or 402. Every candidate shares
/// that one account, so the others failing differently changes nothing.
pub fn router_refused_for_good(text: &str) -> bool {
    router_account_problem(text).is_some()
        || router_failures(text).is_some_and(|all| {
            !all.is_empty()
                && all.iter().all(|s| matches!(s, Some(c) if (400..500).contains(c) && !matches!(c, 408 | 409 | 429)))
        })
}

/// zWork's provider account is out of credit (`Credit`) or its key was refused (`Key`).
#[derive(Debug, PartialEq, Eq)]
pub enum RouterAccountProblem {
    Credit,
    Key,
}

pub fn router_account_problem(text: &str) -> Option<RouterAccountProblem> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("router_out_of_credit") {
        return Some(RouterAccountProblem::Credit);
    }
    if lower.contains("router_key_rejected") {
        return Some(RouterAccountProblem::Key);
    }
    let codes = router_failures(text)?;
    if codes.contains(&Some(402)) {
        Some(RouterAccountProblem::Credit)
    } else if codes.contains(&Some(401)) || (!codes.is_empty() && codes.iter().all(|c| *c == Some(403)) && !lower.contains("flagged")) {
        // A moderation 403 ("your input was flagged") is about the request, not the key.
        Some(RouterAccountProblem::Key)
    } else {
        None
    }
}

/// Transient provider load, transport, and premature-stream failures.
static RETRYABLE_PROVIDER_ERROR_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"overloaded|currently experiencing high demand|rate.?limit|too many requests|",
        // A status code counts only on its own, not inside a longer number or
        // id such as "65000 tokens" or "req_4291…" (pi #11057). No
        // lookbehind in `regex`, so the edges are matched instead.
        r"(?:^|[^A-Za-z0-9])(?:429|500|502|503|504|520|524)(?:[^A-Za-z0-9]|$)|",
        r"service.?unavailable|server.?error|internal.?error|",
        r"provider.?returned.?error|exceeded request buffer limit while retrying upstream|",
        r"network.?error|connection.?error|connection.?refused|connection.?lost|other side closed|",
        r"fetch failed|getaddrinfo|ENOTFOUND|EAI_AGAIN|upstream.?connect|reset before headers|",
        r"socket hang up|socket connection was closed|timed? out|timeout|terminated|",
        r"websocket.?closed|websocket.?error|",
        r"ended without|stream ended before message_stop|stream ended before a terminal response event|",
        r"http2 request did not get a response|retry delay|",
        r"you can retry your request|try your request again|please retry your request|ResourceExhausted|",
        // The same failures in reqwest/hyper words (pi sees Node's wording).
        // "error sending request" is reqwest's "fetch failed": the request
        // never got a response (connect, DNS, timeout).
        r"error sending request|stream read error|error decoding response body|unexpected EOF|connection reset|broken pipe|",
        r"incomplete message|connection closed before message completed",
    ))
    .unwrap()
});

/// True when the text names a transient provider failure: load, transport,
/// 5xx, or a stream that died. Quota and billing limits are not checked here.
pub fn is_transient_provider_text(text: &str) -> bool {
    RETRYABLE_PROVIDER_ERROR_PATTERN.is_match(text)
}

/// Classify one settled errored assistant message (pi
/// `isRetryableAssistantError`): transient transport/provider failures
/// retry; quota and billing limits never do.
pub fn is_retryable_assistant_error(message: &AssistantMessage) -> bool {
    // Another app did the whole job in this one call: asking again would do it twice.
    if message.stop_reason != StopReason::Error || message.provider == crate::acp::PROVIDER {
        return false;
    }
    let Some(error_message) = &message.error_message else {
        return false;
    };
    if NON_RETRYABLE_PROVIDER_LIMIT_ERROR_PATTERN.is_match(error_message) || router_refused_for_good(error_message) {
        return false;
    }
    RETRYABLE_PROVIDER_ERROR_PATTERN.is_match(error_message)
}

/// Exponential backoff for one retry attempt (pi `retryDelayMs`):
/// `base * 2^(attempt-1)` capped at the agent delay ceiling.
pub fn policy_retry_delay_ms(base_delay_ms: u64, max_agent_delay_ms: u64, attempt: u32) -> u64 {
    let shift = attempt.saturating_sub(1).min(63);
    let delay = base_delay_ms.saturating_mul(1u64 << shift);
    delay.min(max_agent_delay_ms)
}

/// How long to wait before retrying a failed attempt: the server's own wait
/// when it sent one, else the policy backoff. `None` when the server asked for
/// longer than zWork waits; the turn then fails and says how long.
pub fn retry_wait_ms(error_message: Option<&str>, base_delay_ms: u64, max_agent_delay_ms: u64, attempt: u32) -> Option<u64> {
    match error_message.and_then(server_wait_secs) {
        Some(secs) if secs.saturating_mul(1000) > DEFAULT_MAX_RETRY_DELAY_MS => None,
        Some(secs) => Some(secs.saturating_mul(1000)),
        None => Some(policy_retry_delay_ms(base_delay_ms, max_agent_delay_ms, attempt)),
    }
}


#[cfg(test)]
mod assistant_error_tests {
    use super::*;

    fn errored(msg: &str) -> AssistantMessage {
        AssistantMessage {
            content: vec![],
            api: crate::harness::types::Api::AnthropicMessages,
            provider: "p".into(),
            model: "m".into(),
            response_model: None,
            response_id: None,
            usage: Default::default(),
            stop_reason: StopReason::Error,
            error_message: Some(msg.into()),
            raw_stop_reason: None,
            end_turn: None,
            timestamp: 0,
        }
    }

    #[test]
    fn dropped_streams_retry_and_quota_does_not() {
        assert!(is_retryable_assistant_error(&errored("stream read error: error decoding response body")));
        assert!(is_retryable_assistant_error(&errored("stream read error: unexpected EOF during chunk size line")));
        assert!(is_retryable_assistant_error(&errored("overloaded error, please retry (503)")));
        assert!(!is_retryable_assistant_error(&errored("insufficient_quota: 429")));
        assert!(!is_retryable_assistant_error(&errored("invalid x-api-key")));
    }

    #[test]
    fn status_codes_count_only_on_their_own() {
        // Real transient statuses, however the provider words them.
        for msg in ["503 Service Unavailable", "upstream returned 502", "HTTP 429: slow down", "(524) timeout at edge", "error_code=500"] {
            assert!(is_retryable_assistant_error(&errored(msg)), "{msg}");
        }
        // Permanent errors that only contain those digits inside a number or id.
        let too_long = r#"400 Bad Request: {"error":{"message":"This model's maximum context length is 65000 tokens"}}"#;
        let with_id = r#"400 Bad Request: {"error":{"message":"Invalid tool schema","request_id":"req_84291f"}}"#;
        assert!(!is_retryable_assistant_error(&errored(too_long)));
        assert!(!is_retryable_assistant_error(&errored(with_id)));
    }

    #[test]
    fn a_request_that_never_got_an_answer_retries() {
        // reqwest's wording when connect, DNS or the request timeout fails;
        // the provider layer no longer retries it, so the runtime must.
        let err = ProviderError::new(None, "request failed: error sending request for url (https://api.example.com/v1/chat/completions)");
        assert!(is_retryable_assistant_error(&errored(&err.format())));
    }

    #[test]
    fn zwork_allowance_429_is_not_retried() {
        let err = ProviderError { status: Some(429), message: "Too Many Requests".into(), headers: Vec::new(), body: Some("root_request_quota_exceeded".into()) };
        assert!(!is_retryable(&err));
        assert!(!is_retryable_assistant_error(&errored(&err.format())));
    }

    #[test]
    fn zwork_free_daily_limit_is_not_retried() {
        let err = ProviderError { status: Some(429), message: "Too Many Requests".into(), headers: Vec::new(), body: Some("free_daily_limit_reached".into()) };
        assert!(!is_retryable(&err));
        assert!(!is_retryable_assistant_error(&errored(&err.format())));
    }

    #[test]
    fn zwork_free_busy_is_not_retried() {
        // A retry would only use up another of the day's free calls.
        let err = ProviderError { status: Some(503), message: "Service Unavailable".into(), headers: Vec::new(), body: Some("free_models_busy".into()) };
        assert!(!is_retryable(&err));
        assert!(!is_retryable_assistant_error(&errored(&err.format())));
    }

    #[test]
    fn zai_out_of_credit_429_is_not_retried() {
        let body = r#"{"error":{"code":"1113","message":"Insufficient balance or no resource package. Please recharge."}}"#;
        let err = ProviderError { status: Some(429), message: "Too Many Requests".into(), headers: Vec::new(), body: Some(body.into()) };
        assert!(!is_retryable(&err));
        assert!(!is_retryable_assistant_error(&errored(&err.format())));
        let throttle = ProviderError { body: Some(r#"{"error":{"message":"Rate limit reached"}}"#.into()), ..err };
        assert!(is_retryable(&throttle));
    }

    #[test]
    fn zworks_own_account_problem_is_never_retried() {
        // A newer cloud names it up front.
        let credit = "upstream HTTP 502 Bad Gateway {\"error\":\"router_out_of_credit; router_upstreams_failed: OpenRouter:a 402 {}\"}";
        assert!(router_refused_for_good(credit));
        assert_eq!(router_account_problem(credit), Some(RouterAccountProblem::Credit));
        assert_eq!(router_account_problem("router_key_rejected; router_upstreams_failed: x"), Some(RouterAccountProblem::Key));
        // An older cloud: one 402 or 401 among transient failures still settles it.
        let mixed = "router_upstreams_failed: OpenRouter:a 402 Payment Required {} | OpenRouter:b unreachable: timeout";
        assert!(router_refused_for_good(mixed));
        assert_eq!(router_account_problem("router_upstreams_failed: A:a 401 {} | B:b 429 {}"), Some(RouterAccountProblem::Key));
        assert_eq!(router_account_problem("router_upstreams_failed: A:a 403 {} | B:b 404 {}"), None);
        let err = ProviderError { status: Some(502), message: "Bad Gateway".into(), headers: Vec::new(), body: Some(mixed.into()) };
        assert!(!is_retryable(&err));
        assert!(!is_retryable_assistant_error(&errored(&err.format())));
    }
}

#[cfg(test)]
mod router_tests {
    use super::*;

    #[test]
    fn router_envelope_statuses_are_read_per_provider() {
        let text = "502 Bad Gateway: router_upstreams_failed: OpenRouter:z-ai/glm-5.3-flash:floor 404 Not Found {\"error\":{}} | OpenRouter:b unreachable: dns error";
        assert_eq!(router_failures(text), Some(vec![Some(404), None]));
        assert_eq!(router_failures("502 Bad Gateway"), None);
        assert!(router_refused_for_good("router_upstreams_failed: A:a 404 Not Found {} | B:b 402 Payment Required {}"));
        assert!(!router_refused_for_good("router_upstreams_failed: A:a 404 Not Found {} | B:b 429 Too Many Requests {}"));
        assert!(!router_refused_for_good("router_upstreams_failed: A:a unreachable: timeout"));
        assert!(!router_refused_for_good("router_upstreams_failed: "));
    }

    #[test]
    fn router_refusals_are_not_retried() {
        let mut err = ProviderError::new(Some(502), "Bad Gateway");
        err.body = Some("router_upstreams_failed: A:a 404 Not Found {}".into());
        assert!(!is_retryable(&err));
        let mut err = ProviderError::new(Some(502), "Bad Gateway");
        err.body = Some("router_upstreams_failed: A:a unreachable: timeout".into());
        assert!(is_retryable(&err));
    }
}
