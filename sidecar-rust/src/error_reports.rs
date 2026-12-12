//! Error reports: when something breaks that the user didn't cause (a rate
//! limit, a provider failure, a run that stops, a crash), send a short,
//! scrubbed note to the zWork server, which groups them into Linear issues.
//!
//! Off with Settings → Privacy → "Send error reports". What leaves the
//! computer: the kind of error, the provider, the app version, the OS, the
//! install id and the error text with keys, the home folder, paths, file
//! names and long numbers removed (the same scrubber as Send logs). Never chat
//! text or tool output. Stop and a declined approval aren't failures, so they
//! never get here.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::json;

/// Reports one install may send per hour, all kinds together.
const PER_HOUR: usize = 10;
/// The same error is sent once per hour at most.
const SAME_ERROR_EVERY: Duration = Duration::from_secs(3600);
const MAX_MESSAGE_CHARS: usize = 300;

/// What kind of failure a provider error is, for grouping.
pub fn kind_of(message: &str) -> &'static str {
    let m = message.to_ascii_lowercase();
    if m.contains("429") || m.contains("rate limit") || m.contains("rate_limit") || m.contains("too many requests") {
        "rate_limit"
    } else if m.contains("without a terminal event") || m.contains("stream ended") {
        "run_stopped"
    } else {
        "provider_error"
    }
}

fn path_and_file_patterns() -> &'static [Regex] {
    static P: OnceLock<Vec<Regex>> = OnceLock::new();
    P.get_or_init(|| {
        [
            // Email addresses, before file names eat their domain.
            r"[\w.+\-]+@[\w\-]+(?:\.[\w\-]+)+",
            // Paths: /a/b, ~/a, C:\a\b.
            r#"(?:[A-Za-z]:\\|~/|/)[^\s"'<>|]*[/\\][^\s"'<>|]*"#,
            // File names: word.ext.
            r"\b[\w\-]+\.(?:[a-z0-9]{1,5})\b",
        ]
        .into_iter()
        .map(|re| Regex::new(re).expect("valid pattern"))
        .collect()
    })
}

/// The error text with keys, the home folder, paths and file names removed,
/// cut to a few hundred characters.
pub fn scrub(message: &str, secrets: &[String], home: Option<&str>) -> String {
    let mut out = crate::logs_report::redact(message, secrets, home);
    for re in path_and_file_patterns() {
        out = re.replace_all(&out, "[removed]").into_owned();
    }
    out.chars().take(MAX_MESSAGE_CHARS).collect()
}

/// Error types and codes providers send that say what failed without
/// quoting anyone's text. Anything else in an error body is dropped.
const KNOWN_CODES: &[&str] = &[
    "invalid_request_error", "authentication_error", "permission_error", "not_found_error",
    "rate_limit_error", "rate_limit_exceeded", "overloaded_error", "api_error", "server_error",
    "insufficient_quota", "context_length_exceeded", "model_not_found", "invalid_api_key",
    "content_filter", "content_policy_violation", "tool_use_failed", "timeout", "service_unavailable",
];

/// A provider error cut to what's safe to send: the text before the body
/// (usually "429 Too Many Requests") and the known error codes in it. Error
/// bodies can quote the model's output or the user's input, so the rest of
/// the body never leaves.
pub fn provider_summary(message: &str) -> String {
    let head = message.split(['{', '"', '\'', '`']).next().unwrap_or("").trim().trim_end_matches(':').trim();
    let lower = message.to_ascii_lowercase();
    let codes: Vec<&str> = KNOWN_CODES.iter().copied().filter(|c| lower.contains(c)).collect();
    if codes.is_empty() {
        head.to_string()
    } else {
        format!("{head} [{}]", codes.join(", "))
    }
}

/// A panic message with anything in quotes or backticks taken out: Rust
/// panics quote the values involved, which can be the user's text. From a
/// quote that never closes, everything after it goes.
pub fn crash_summary(message: &str) -> String {
    static Q: OnceLock<Regex> = OnceLock::new();
    let quoted = Q.get_or_init(|| Regex::new(r#"(?s)`[^`]*`|"[^"]*"|'[^']*'"#).expect("valid pattern"));
    let out = quoted.replace_all(message, "…");
    out.split(['`', '"', '\'']).next().unwrap_or("").trim().to_string()
}

/// Per-install throttle: `PER_HOUR` reports an hour, one per error per hour.
#[derive(Default)]
pub struct Throttle {
    window_start: Option<Instant>,
    sent: usize,
    last_by_key: HashMap<String, Instant>,
}

impl Throttle {
    pub fn allow(&mut self, key: &str, now: Instant) -> bool {
        if self.window_start.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(3600)) {
            self.window_start = Some(now);
            self.sent = 0;
        }
        if self.sent >= PER_HOUR {
            return false;
        }
        if self.last_by_key.get(key).is_some_and(|t| now.duration_since(*t) < SAME_ERROR_EVERY) {
            return false;
        }
        self.last_by_key.retain(|_, t| now.duration_since(*t) < SAME_ERROR_EVERY);
        self.last_by_key.insert(key.to_string(), now);
        self.sent += 1;
        true
    }
}

fn throttle() -> &'static Mutex<Throttle> {
    static T: OnceLock<Mutex<Throttle>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// Send a report in the background, if the user allows it and the throttle
/// does. Never blocks and never fails the caller.
pub fn report(kind: &str, provider: &str, message: &str) {
    send(kind, provider, &provider_summary(message), "");
}

/// A panic: its text (scrubbed) and the place in zWork's code, which holds
/// nothing of the user's.
pub fn report_crash(message: &str, location: &str) {
    let place = location.rsplit_once("src/").map_or(location, |(_, p)| p);
    send("crash", "", &crash_summary(message), &format!(" at {place}"));
}

/// A screen crash (a React render error, sent by the ErrorBoundary): the
/// error text up to its first quote, and the nearest component name when it
/// looks like one. JS errors quote values ("reading 'title'") and English
/// apostrophes pair up wrongly with quotes, so everything from the first
/// quote mark goes, not just the quoted parts.
pub fn render_summary(message: &str, component: &str) -> (String, String) {
    let message: String = message.chars().take(1000).collect();
    let component = component.trim();
    let named = !component.is_empty()
        && component.len() <= 60
        && component.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    let suffix = if named { format!(" in {component}") } else { String::new() };
    let message = without_http_body(&message);
    let head = message.split(['`', '"', '\'', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}']).next().unwrap_or("");
    (head.trim().to_string(), suffix)
}

/// The app's API calls fail as "500 Internal Server Error: <response body>"
/// (optionally after "Error: "), and a body can be prose the scrubber keeps.
/// Keep the status, drop the body.
fn without_http_body(message: &str) -> &str {
    let skip = match message.split_once(": ") {
        Some((name, _)) if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) => name.len() + 2,
        _ => 0,
    };
    let rest = message[skip..].as_bytes();
    let status = rest.len() >= 3 && rest[..3].iter().all(u8::is_ascii_digit) && rest.get(3).is_none_or(|b| *b == b' ' || *b == b':');
    match message[skip..].find(": ") {
        Some(i) if status => message[..skip + i].trim_end(),
        _ => message,
    }
}

#[derive(serde::Deserialize)]
pub struct RenderCrash {
    #[serde(default)]
    message: String,
    #[serde(default)]
    component: String,
}

/// `POST /api/errors/render` → 204. Sent as kind `crash` from provider
/// `screen`, a kind the cloud already takes.
pub async fn render_handler(axum::Json(r): axum::Json<RenderCrash>) -> axum::http::StatusCode {
    let (message, suffix) = render_summary(&r.message, &r.component);
    send("crash", "screen", &message, &suffix);
    axum::http::StatusCode::NO_CONTENT
}

fn send(kind: &str, provider: &str, message: &str, suffix: &str) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
    let mut settings = crate::settings::load();
    // Debug builds (local runs, the e2e suite) only send when asked to, so
    // testing doesn't fill the real error list.
    let debug_quiet = cfg!(debug_assertions) && std::env::var("ZWORK_ERROR_REPORTS").as_deref() != Ok("1");
    // CI (the benchmark runs a release build against real providers) never reports.
    let in_ci = std::env::var_os("CI").is_some();
    if !settings.error_reports_enabled || cfg!(test) || debug_quiet || in_ci {
        return;
    }
    if settings.telemetry_install_id.is_empty() {
        // Settings saved before error reports existed have no install id yet;
        // saving makes one, so the cloud can cap reports per install.
        crate::settings::save(&mut settings);
    }
    let mut secrets: Vec<String> = settings.api_keys.values().cloned().collect();
    secrets.extend(std::env::var("ZWORK_SIDECAR_TOKEN").ok());
    let home = dirs::home_dir().map(|p| p.display().to_string());
    let message = scrub(message, &secrets, home.as_deref()) + suffix;
    let key = format!("{kind}|{provider}|{}", message.chars().filter(|c| !c.is_ascii_digit()).collect::<String>());
    if !throttle().lock().map(|mut t| t.allow(&key, Instant::now())).unwrap_or(false) {
        return;
    }
    let body = json!({
        "kind": kind,
        "provider": provider,
        "message": message,
        "app_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "install_id": settings.telemetry_install_id,
    });
    let url = format!("{}/errors/report", crate::logs_report::cloud_base(&settings).trim_end_matches('/'));
    handle.spawn(async move {
        let _ = reqwest::Client::new().post(url).timeout(Duration::from_secs(20)).json(&body).send().await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_removes_keys_paths_and_file_names() {
        let raw = "401 bad key sk-abcdefghijklmnopqrstuv for /Users/ana/Documents/plan.docx and report.pdf at C:\\Users\\ana\\x.txt";
        let out = scrub(raw, &["mysecretvalue1".into()], Some("/Users/ana"));
        for leak in ["sk-abc", "ana", "plan", "report.pdf", "x.txt", "Documents"] {
            assert!(!out.contains(leak), "{leak} left in: {out}");
        }
        assert!(out.starts_with("401 bad key"));
        assert!(scrub(&"x".repeat(1000), &[], None).len() <= MAX_MESSAGE_CHARS);
    }

    #[test]
    fn emails_are_removed() {
        let out = scrub("account ana@example.com is over quota", &[], None);
        assert!(!out.contains("ana") && !out.contains("example"), "{out}");
    }

    #[test]
    fn crashes_drop_quoted_text() {
        let panic = "byte index 5 is not a char boundary; it is inside 'é' (bytes 4..6) of `hello wörld, my secret plan`";
        assert_eq!(crash_summary(panic), "byte index 5 is not a char boundary; it is inside … (bytes 4..6) of …");
        assert_eq!(crash_summary("bad value `never closed and private"), "bad value");
    }

    #[test]
    fn provider_errors_keep_status_and_known_codes_only() {
        let groq = r#"400 Bad Request: {"error":{"message":"Failed to call a function","type":"invalid_request_error","code":"tool_use_failed","failed_generation":"Dear Ana, about your divorce"}}"#;
        assert_eq!(provider_summary(groq), "400 Bad Request [invalid_request_error, tool_use_failed]");
        let quoted = "content blocked: the input 'my private words' was flagged";
        assert_eq!(provider_summary(quoted), "content blocked: the input");
        assert_eq!(provider_summary("429 Too Many Requests"), "429 Too Many Requests");
    }

    #[test]
    fn throttle_caps_repeats_and_the_hourly_total() {
        let mut t = Throttle::default();
        let now = Instant::now();
        assert!(t.allow("a", now));
        assert!(!t.allow("a", now + Duration::from_secs(60)), "same error twice in an hour");
        for i in 1..PER_HOUR {
            assert!(t.allow(&format!("k{i}"), now));
        }
        assert!(!t.allow("one-more", now), "over the hourly total");
        let later = now + Duration::from_secs(3601);
        assert!(t.allow("a", later), "a new hour starts over");
    }

    #[test]
    fn screen_crashes_drop_quoted_text_and_odd_component_names() {
        let (m, s) = render_summary("TypeError: can't read 'my secret plan' of undefined", "ChatView");
        assert_eq!(m, "TypeError: can");
        let (m, _) = render_summary("TypeError: Cannot read properties of undefined (reading 'Dear Ana')", "");
        assert_eq!(m, "TypeError: Cannot read properties of undefined (reading");
        assert_eq!(s, " in ChatView");
        let (m, s) = render_summary("Error: Minified React error #31", "x (http://a/b.js)");
        assert_eq!(m, "Error: Minified React error #31");
        assert_eq!(s, "", "not a component name");
        assert!(render_summary(&"y".repeat(5000), "").0.chars().count() <= 1000);
    }

    #[test]
    fn api_failures_keep_the_status_and_drop_the_response_body() {
        let msg = |m: &str| render_summary(m, "").0;
        assert_eq!(msg("Error: 500 Internal Server Error: Dear Ana, your contract draft failed"), "Error: 500 Internal Server Error");
        assert_eq!(msg("Error: 404 : no crew member named Bob"), "Error: 404");
        assert_eq!(msg("422 Unprocessable Entity: bad body"), "422 Unprocessable Entity");
        assert_eq!(msg("TypeError: x is undefined: really"), "TypeError: x is undefined: really", "not an HTTP status");
        assert_eq!(msg("Error: 5000 rows: too many"), "Error: 5000 rows: too many", "not a status code");
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("429 Too Many Requests"), "rate_limit");
        assert_eq!(kind_of("Provider stream ended without a terminal event"), "run_stopped");
        assert_eq!(kind_of("502 Bad Gateway"), "provider_error");
    }
}
