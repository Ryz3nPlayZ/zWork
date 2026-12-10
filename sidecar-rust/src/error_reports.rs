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
    send(kind, provider, message, "");
}

/// A panic: its text (scrubbed) and the place in zWork's code, which holds
/// nothing of the user's.
pub fn report_crash(message: &str, location: &str) {
    let place = location.rsplit_once("src/").map_or(location, |(_, p)| p);
    send("crash", "", message, &format!(" at {place}"));
}

fn send(kind: &str, provider: &str, message: &str, suffix: &str) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
    let mut settings = crate::settings::load();
    // Debug builds (local runs, the e2e suite) only send when asked to, so
    // testing doesn't fill the real error list.
    let debug_quiet = cfg!(debug_assertions) && std::env::var("ZWORK_ERROR_REPORTS").as_deref() != Ok("1");
    if !settings.error_reports_enabled || cfg!(test) || debug_quiet {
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
    fn kinds() {
        assert_eq!(kind_of("429 Too Many Requests"), "rate_limit");
        assert_eq!(kind_of("Provider stream ended without a terminal event"), "run_stopped");
        assert_eq!(kind_of("502 Bad Gateway"), "provider_error");
    }
}
