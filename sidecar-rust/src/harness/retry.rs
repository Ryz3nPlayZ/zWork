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
        s
    }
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
    if err.body.as_deref().is_some_and(is_provider_limit_error) {
        return false;
    }
    match err.status {
        None => true,
        Some(s) => s == 408 || s == 409 || s == 429 || s >= 500,
    }
}

fn validate_server_delay(delay_ms: u64, max_ms: Option<u64>, message: &str) -> Result<u64, ProviderError> {
    let max = max_ms.unwrap_or(DEFAULT_MAX_RETRY_DELAY_MS);
    if max > 0 && delay_ms > max {
        return Err(ProviderError::new(
            None,
            format!(
                "Server requested {}s retry delay (max: {}s). {}",
                (delay_ms + 999) / 1000,
                (max + 999) / 1000,
                message
            ),
        ));
    }
    Ok(delay_ms)
}

fn retry_delay_ms(err: &ProviderError, retry_index: u32, max_ms: Option<u64>) -> Result<u64, ProviderError> {
    if let Some(v) = err.header("retry-after-ms").and_then(|v| v.trim().parse::<f64>().ok()) {
        return validate_server_delay(v.max(0.0) as u64, max_ms, &err.message);
    }
    if let Some(v) = err.header("retry-after") {
        let delay = match v.trim().parse::<f64>() {
            Ok(secs) => (secs * 1000.0).max(0.0) as u64,
            Err(_) => match chrono::DateTime::parse_from_rfc2822(v.trim()) {
                Ok(dt) => (dt.timestamp_millis() - chrono::Utc::now().timestamp_millis()).max(0) as u64,
                Err(_) => 0,
            },
        };
        return validate_server_delay(delay, max_ms, &err.message);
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
        assert!(err.message.contains("retry delay"));
    }
}

// ---------------------------------------------------------------------------
// Durable assistant retry classification (pi-ai retry.ts)
// ---------------------------------------------------------------------------

use std::sync::LazyLock;
use regex::Regex;

use super::types::{now_ms, AssistantMessage, StopReason};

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

/// Classify one settled errored assistant message (pi
/// `isRetryableAssistantError`): transient transport/provider failures
/// retry; quota and billing limits never do.
pub fn is_retryable_assistant_error(message: &AssistantMessage) -> bool {
    if message.stop_reason != StopReason::Error {
        return false;
    }
    let Some(error_message) = &message.error_message else {
        return false;
    };
    if NON_RETRYABLE_PROVIDER_LIMIT_ERROR_PATTERN.is_match(error_message) {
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

/// When the next attempt may start (pi `retryNotBefore`).
pub fn retry_not_before(base_delay_ms: u64, max_agent_delay_ms: u64, attempt: u32) -> u64 {
    (now_ms() as u64).saturating_add(policy_retry_delay_ms(base_delay_ms, max_agent_delay_ms, attempt))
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
}
