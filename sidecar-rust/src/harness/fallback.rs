//! Backup models (THE-126): when the chosen model can't answer for a reason
//! retrying won't fix, the turn moves to the next model in the user's
//! `backup_models` list. This module holds the rules; `agent::harness_turn`
//! applies them.
//!
//! Only provider-side failures switch: down, overloaded, rate limited, out of
//! credit. A rejected request, a bad key, a refusal or the user's Stop never
//! does. Callers pass only errored turns (`StopReason::Error`), never aborts.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use regex::Regex;

use super::overflow::is_overflow_text;
use super::retry::{is_provider_limit_error, is_transient_provider_text, server_wait_secs};

/// Most backups kept in the setting.
pub const MAX_BACKUPS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    RateLimited,
    Overloaded,
    OutOfCredit,
    Down,
}

/// Failures the user has to fix, or that any model would hit: switching
/// would hide them. A request the provider rejected (a 4xx other than 402,
/// 408 and 429) counts too, whatever its body says.
static NEVER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^\s*4(?:0[013-79]|1\d|2[0-8]|[3-9]\d)\b|",
        r"(?:^|[^A-Za-z0-9])(?:401|403)(?:[^A-Za-z0-9]|$)|unauthori[sz]ed|forbidden|",
        r"invalid.?api.?key|incorrect api key|authentication|permission.?denied",
    ))
    .unwrap()
});

static RATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)rate.?limit|too many requests|throttl|resource.?exhausted|(?:^|[^A-Za-z0-9])429(?:[^A-Za-z0-9]|$)").unwrap()
});

static OVERLOADED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)overloaded|high demand|(?:^|[^A-Za-z0-9])529(?:[^A-Za-z0-9]|$)").unwrap()
});

/// Why this error should move the turn to a backup model, or `None` to fail
/// (or retry) as today.
pub fn fallback_reason(error: &str) -> Option<Reason> {
    if NEVER.is_match(error) || is_overflow_text(error) {
        None
    } else if is_provider_limit_error(error) {
        Some(Reason::OutOfCredit)
    } else if RATE.is_match(error) {
        Some(Reason::RateLimited)
    } else if OVERLOADED.is_match(error) {
        Some(Reason::Overloaded)
    } else if is_transient_provider_text(error) || error.trim_start().starts_with("408") {
        Some(Reason::Down)
    } else {
        None
    }
}

/// Models sitting out after a failure, in memory for this app run.
#[derive(Debug, Default)]
pub struct Bench {
    out: HashMap<String, (Instant, u32, Reason)>,
}

/// The app's one bench, keyed by the model id the user picked.
pub fn bench() -> MutexGuard<'static, Bench> {
    static BENCH: LazyLock<Mutex<Bench>> = LazyLock::new(Mutex::default);
    BENCH.lock().unwrap_or_else(|e| e.into_inner())
}

impl Bench {
    /// Takes `model` out of the rotation and returns for how long:
    /// the provider's own wait (60 s if none) for a rate limit, 30 minutes
    /// for no credit, and 30 s doubling per failure in a row (to 10 minutes)
    /// when it's down or overloaded.
    pub fn sit_out(&mut self, model: &str, reason: Reason, error: &str, now: Instant) -> Duration {
        let strikes = self.out.get(model).map_or(0, |(_, s, _)| *s) + 1;
        let wait = match reason {
            Reason::RateLimited => Duration::from_secs(server_wait_secs(error).unwrap_or(60)),
            Reason::OutOfCredit => Duration::from_secs(30 * 60),
            Reason::Down | Reason::Overloaded => Duration::from_secs((30u64 << (strikes - 1).min(5)).min(600)),
        };
        self.out.insert(model.to_string(), (now + wait, strikes, reason));
        wait
    }

    /// The model answered: it's back in, and its failure count starts over.
    pub fn answered(&mut self, model: &str) {
        self.out.remove(model);
    }

    pub fn is_out(&self, model: &str, now: Instant) -> bool {
        self.why_out(model, now).is_some()
    }

    /// Why `model` is sitting out right now, if it is.
    pub fn why_out(&self, model: &str, now: Instant) -> Option<Reason> {
        self.out.get(model).filter(|(until, _, _)| now < *until).map(|(_, _, r)| *r)
    }

    /// The model to ask: the chosen one if it's in, else the first backup
    /// that is. `None` when every one is sitting out.
    pub fn pick<'a>(&self, chosen: &'a str, backups: &'a [String], now: Instant) -> Option<&'a str> {
        std::iter::once(chosen)
            .chain(backups.iter().map(String::as_str))
            .find(|m| !self.is_out(m, now))
    }
}

/// The line shown in the chat above a reply from a backup model.
pub fn note(reason: Reason, from: &str, to: &str) -> String {
    let why = match reason {
        Reason::RateLimited | Reason::Overloaded => "is busy right now",
        Reason::OutOfCredit => "is out of credit",
        Reason::Down => "isn't responding right now",
    };
    format!("{from} {why}, so {to} answered this one.")
}

/// The saved list: trimmed, no blanks or repeats, at most `MAX_BACKUPS`.
pub fn clean_list(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in list {
        let id = id.trim().to_string();
        if !id.is_empty() && !out.contains(&id) && out.len() < MAX_BACKUPS {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_only_on_provider_trouble() {
        let r = fallback_reason;
        assert_eq!(r("429 Too Many Requests (retry after 20s)"), Some(Reason::RateLimited));
        assert_eq!(r("RESOURCE_EXHAUSTED: try later"), Some(Reason::RateLimited));
        assert_eq!(r("529 overloaded_error: Overloaded"), Some(Reason::Overloaded));
        assert_eq!(r("503 Service Unavailable"), Some(Reason::Down));
        assert_eq!(r("error sending request for url"), Some(Reason::Down));
        assert_eq!(r("Provider stream ended without a terminal event"), Some(Reason::Down));
        assert_eq!(r("429 insufficient_quota: You exceeded your current quota"), Some(Reason::OutOfCredit));
        assert_eq!(r("402 Insufficient balance"), Some(Reason::OutOfCredit));
        assert_eq!(r("408 Request Timeout"), Some(Reason::Down));
        assert_eq!(r("Throttling error: Too many tokens, please wait"), Some(Reason::RateLimited));
    }

    #[test]
    fn never_switches_on_user_or_request_errors() {
        let r = fallback_reason;
        assert_eq!(r("401 Unauthorized: invalid x-api-key"), None);
        assert_eq!(r("403 Forbidden"), None);
        assert_eq!(r("400 Bad Request: messages.0.content is empty"), None);
        assert_eq!(r("400 prompt is too long: 210000 tokens > 200000 maximum"), None);
        assert_eq!(r("This model's maximum context length is 131072 tokens"), None);
        assert_eq!(r("I can't help with that."), None);
        assert_eq!(r("400 Bad Request: Provider returned error"), None, "a rejected request, whatever its body says");
        assert_eq!(r("413 request_too_large"), None);
        assert_eq!(r("Error: 65000 tokens in req_4291abc"), None, "numbers inside ids aren't statuses");
    }

    #[test]
    fn sit_out_times() {
        let mut b = Bench::default();
        let t = Instant::now();
        let rl = "429 Too Many Requests (retry after 20s)";
        assert_eq!(b.sit_out("a", Reason::RateLimited, rl, t), Duration::from_secs(20));
        assert_eq!(b.sit_out("a", Reason::RateLimited, "429", t), Duration::from_secs(60));
        assert_eq!(b.sit_out("c", Reason::OutOfCredit, "", t), Duration::from_secs(1800));
        let down: Vec<u64> = (0..7).map(|_| b.sit_out("d", Reason::Down, "", t).as_secs()).collect();
        assert_eq!(down, [30, 60, 120, 240, 480, 600, 600]);
        b.answered("d");
        assert_eq!(b.sit_out("d", Reason::Down, "", t), Duration::from_secs(30), "a success starts over");
    }

    #[test]
    fn picks_the_first_model_that_is_in() {
        let mut b = Bench::default();
        let t = Instant::now();
        let backups = vec!["b".to_string(), "c".to_string()];
        assert_eq!(b.pick("a", &backups, t), Some("a"));
        b.sit_out("a", Reason::Down, "", t);
        assert_eq!(b.why_out("a", t), Some(Reason::Down));
        assert_eq!(b.pick("a", &backups, t), Some("b"));
        b.sit_out("b", Reason::OutOfCredit, "", t);
        assert_eq!(b.pick("a", &backups, t), Some("c"));
        b.sit_out("c", Reason::RateLimited, "", t);
        assert_eq!(b.pick("a", &backups, t), None);
        assert_eq!(b.pick("a", &backups, t + Duration::from_secs(31)), Some("a"), "back after its wait");
        assert_eq!(b.pick("a", &[], t), None);
    }

    #[test]
    fn note_reads_plainly() {
        assert_eq!(note(Reason::RateLimited, "Claude Sonnet", "GPT-5"), "Claude Sonnet is busy right now, so GPT-5 answered this one.");
        assert_eq!(note(Reason::OutOfCredit, "A", "B"), "A is out of credit, so B answered this one.");
        assert_eq!(note(Reason::Down, "A", "B"), "A isn't responding right now, so B answered this one.");
    }

    #[test]
    fn list_is_cleaned() {
        let l = |v: &[&str]| clean_list(v.iter().map(|s| s.to_string()).collect());
        assert_eq!(l(&[" a ", "", "a", "b"]), ["a", "b"]);
        assert_eq!(l(&["1", "2", "3", "4", "5", "6"]).len(), MAX_BACKUPS);
    }
}
