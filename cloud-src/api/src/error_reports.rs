//! Error reports the desktop app sends on its own when something breaks (a
//! rate limit, a provider failure, a run that stops, a crash). The app scrubs
//! them first (sidecar-rust/src/error_reports.rs): no keys, chat text or file
//! names.
//!
//! Reports are grouped by a fingerprint (kind + provider + the message with
//! numbers and ids stripped) into one row per kind of error, with a count and
//! the app versions it showed up on. With `LINEAR_API_KEY` set, each new kind
//! opens a Linear issue in team `LINEAR_TEAM_KEY` (default THE) and later
//! reports update its count, at most hourly. Without the key, reports are
//! still stored and grouped, and filing is skipped. Either way the owner gets
//! one email about each kind (owner_mail.rs).

use crate::http_body::{self, CappedBody};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::{
    extract::{Json, State},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};

use super::{ensure_owner_or_service, owner_mail, AppState};

const KINDS: &[&str] = &["rate_limit", "provider_error", "run_stopped", "crash"];
/// Reports one install may send per hour (the app sends at most 10).
const INSTALL_PER_HOUR: u32 = 30;
/// App versions kept per kind, newest last.
const MAX_VERSIONS: i32 = 20;
/// New kinds of error the server takes per day. Past this, reports count
/// into one "other" row, so a flood of made-up errors can't fill the table
/// or Linear.
const NEW_KINDS_PER_DAY: i64 = 50;
/// A kind is filed in Linear once this many installs have reported it, so
/// one install alone can't open issues.
const INSTALLS_TO_FILE: usize = 2;
/// Hashed install ids kept per kind (only "at least two" matters).
const MAX_INSTALLS: i32 = 5;
const OVERFLOW_FINGERPRINT: &str = "other";

pub async fn ensure_table(db: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS error_kinds (
            fingerprint TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            provider TEXT NOT NULL,
            message TEXT NOT NULL,
            count BIGINT NOT NULL DEFAULT 1,
            app_versions TEXT[] NOT NULL DEFAULT '{}',
            first_seen TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            last_seen TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            linear_issue_id TEXT,
            linear_url TEXT,
            linear_synced_at TIMESTAMPTZ,
            installs TEXT[] NOT NULL DEFAULT '{}'
        );
        "#,
    )
    .execute(db)
    .await?;
    // Databases that ran the first version of this table lack `installs`.
    sqlx::query("ALTER TABLE error_kinds ADD COLUMN IF NOT EXISTS installs TEXT[] NOT NULL DEFAULT '{}';")
        .execute(db)
        .await?;
    sqlx::query("ALTER TABLE error_kinds ADD COLUMN IF NOT EXISTS mailed_at TIMESTAMPTZ;").execute(db).await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_error_kinds_last_seen ON error_kinds(last_seen DESC);")
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct ErrorReport {
    kind: String,
    #[serde(default)]
    provider: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    install_id: String,
}

/// Only letters, digits, spaces and `._-`: provider names and versions end
/// up in Linear markdown.
fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_alphanumeric() || " ._-".contains(*c)).collect::<String>().trim().to_string()
}

/// The message on one line with no backticks, so it can't break out of the
/// code block in the Linear issue.
fn one_line(text: &str) -> String {
    text.replace(['`', '\n', '\r'], " ").trim().to_string()
}

fn over_new_kind_cap(new_kinds_today: i64) -> bool {
    new_kinds_today >= NEW_KINDS_PER_DAY
}

fn ready_to_file(installs: usize) -> bool {
    installs >= INSTALLS_TO_FILE
}

/// The message with ids and numbers taken out, so "429 after 1200ms (req
/// 8f3a…)" and "429 after 900ms (req 77c1…)" group together.
fn normalize(message: &str) -> String {
    message
        .to_lowercase()
        .split_whitespace()
        .map(|w| {
            let digits = w.chars().filter(char::is_ascii_digit).count();
            if digits > 0 && w.chars().count() >= 8 {
                "<id>".to_string()
            } else {
                let mut out = String::new();
                for c in w.chars() {
                    if c.is_ascii_digit() {
                        if !out.ends_with('#') {
                            out.push('#');
                        }
                    } else {
                        out.push(c);
                    }
                }
                out
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(240)
        .collect()
}

fn fingerprint(kind: &str, provider: &str, message: &str) -> String {
    let digest = Sha256::digest(format!("{kind}|{}|{}", provider.to_lowercase(), normalize(message)));
    hex::encode(&digest[..8])
}

/// Per-install hourly cap, kept in memory (a restart resets it).
fn install_allowed(counts: &mut HashMap<String, (Instant, u32)>, install: &str, now: Instant) -> bool {
    if counts.len() > 50_000 {
        counts.retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(3600));
    }
    let entry = counts.entry(install.to_string()).or_insert((now, 0));
    if now.duration_since(entry.0) >= Duration::from_secs(3600) {
        *entry = (now, 0);
    }
    entry.1 += 1;
    entry.1 <= INSTALL_PER_HOUR
}

fn install_counts() -> &'static Mutex<HashMap<String, (Instant, u32)>> {
    static C: OnceLock<Mutex<HashMap<String, (Instant, u32)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// The Linear key, if the server has one. Empty counts as unset.
fn filing_key(raw: Option<String>) -> Option<String> {
    raw.map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

fn check(r: &ErrorReport) -> Result<(), &'static str> {
    if !KINDS.contains(&r.kind.as_str()) {
        return Err("unknown kind");
    }
    if r.provider.len() > 64 || r.message.len() > 600 || r.app_version.len() > 32 || r.install_id.len() > 64 {
        return Err("field too long");
    }
    Ok(())
}

/// `POST /api/errors/report` → `{ ok }`. No sign-in: the app sends these on
/// its own, and they hold nothing tied to a person.
pub async fn submit(State(state): State<AppState>, Json(r): Json<ErrorReport>) -> (StatusCode, Json<Value>) {
    if let Err(e) = check(&r) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": e })));
    }
    let install = if r.install_id.is_empty() { "unknown" } else { r.install_id.as_str() };
    let allowed = install_counts().lock().map(|mut c| install_allowed(&mut c, install, Instant::now())).unwrap_or(false);
    if !allowed {
        return (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": "too many reports" })));
    }
    let (mut kind, mut provider, mut message) = (r.kind.clone(), plain(&r.provider), one_line(&r.message));
    let version = plain(&r.app_version);
    let install = hex::encode(&Sha256::digest(install.as_bytes())[..6]);
    let mut fp = fingerprint(&kind, &provider, &message);
    let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM error_kinds WHERE fingerprint = $1)")
        .bind(&fp)
        .fetch_one(&state.db)
        .await
        .unwrap_or(false);
    if !known {
        // A new kind: drop kinds nobody has hit in 30 days, then check the daily cap.
        let _ = sqlx::query("DELETE FROM error_kinds WHERE last_seen < NOW() - INTERVAL '30 days'").execute(&state.db).await;
        let today: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM error_kinds WHERE first_seen > NOW() - INTERVAL '1 day'")
            .fetch_one(&state.db)
            .await
            .unwrap_or(i64::MAX);
        if over_new_kind_cap(today) {
            fp = OVERFLOW_FINGERPRINT.to_string();
            kind = "other".into();
            provider = String::new();
            message = "New kinds of error over the daily cap".into();
        }
    }
    let stored = sqlx::query(
        r#"
        INSERT INTO error_kinds (fingerprint, kind, provider, message, app_versions, installs)
        VALUES ($1, $2, $3, $4, CASE WHEN $5 = '' THEN '{}'::TEXT[] ELSE ARRAY[$5] END, ARRAY[$7])
        ON CONFLICT (fingerprint) DO UPDATE SET
            count = error_kinds.count + 1,
            last_seen = NOW(),
            installs = CASE
                WHEN $7 = ANY(error_kinds.installs) OR cardinality(error_kinds.installs) >= $8 THEN error_kinds.installs
                ELSE error_kinds.installs || $7
            END,
            app_versions = CASE
                WHEN $5 = '' OR $5 = ANY(error_kinds.app_versions) THEN error_kinds.app_versions
                ELSE (error_kinds.app_versions || $5)[GREATEST(1, cardinality(error_kinds.app_versions) + 2 - $6):]
            END
        RETURNING installs
        "#,
    )
    .bind(&fp)
    .bind(&kind)
    .bind(&provider)
    .bind(&message)
    .bind(&version)
    .bind(MAX_VERSIONS)
    .bind(&install)
    .bind(MAX_INSTALLS)
    .fetch_one(&state.db)
    .await;
    let installs: Vec<String> = match stored {
        Ok(row) => row.get("installs"),
        Err(e) => {
            tracing::error!("error report insert failed: {e}");
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "could not save the report" })));
        }
    };
    if ready_to_file(installs.len()) {
        // Once for each kind: whoever sets `mailed_at` writes the email.
        let first = sqlx::query(
            "UPDATE error_kinds SET mailed_at = NOW() WHERE fingerprint = $1 AND mailed_at IS NULL \
             RETURNING kind, provider, message, app_versions",
        )
        .bind(&fp)
        .fetch_optional(&state.db)
        .await;
        if let Ok(Some(row)) = first {
            let (kind, provider, message): (String, String, String) = (row.get("kind"), row.get("provider"), row.get("message"));
            let mail = owner_mail::for_error(&issue_title(&kind, &provider, &message), &message, &row.get::<Vec<String>, _>("app_versions"));
            owner_mail::queue(&state, mail).await;
        }
    }
    let key = filing_key(std::env::var("LINEAR_API_KEY").ok());
    if let (Some(key), true) = (key, ready_to_file(installs.len()) && fp != OVERFLOW_FINGERPRINT) {
        let state = state.clone();
        tokio::spawn(async move { file_in_linear(&state, &fp, &key).await });
    }
    (StatusCode::OK, Json(json!({ "ok": true })))
}

fn issue_title(kind: &str, provider: &str, message: &str) -> String {
    let what = match kind {
        "rate_limit" => "Rate limit",
        "run_stopped" => "Run stopped",
        "crash" => "Crash",
        _ => "Provider error",
    };
    let short: String = message.chars().take(80).collect();
    match provider {
        "" => format!("App error · {what}: {short}"),
        p => format!("App error · {what} ({p}): {short}"),
    }
}

fn issue_description(kind: &str, provider: &str, message: &str, count: i64, versions: &[String], first_seen: &str) -> String {
    format!(
        "Reported automatically by the zWork app.\n\n\
         * Kind: {kind}\n* Provider: {}\n* Reports: {count}\n* App versions: {}\n* First seen: {first_seen}\n\n\
         Latest message (scrubbed on the user's computer):\n\n```\n{message}\n```",
        if provider.is_empty() { "none" } else { provider },
        if versions.is_empty() { "unknown".to_string() } else { versions.join(", ") },
    )
}

/// Opens the Linear issue for a new kind, or updates the count on the one it
/// has. Claims the row first, so a burst of reports files once, and updates
/// at most hourly.
async fn file_in_linear(state: &AppState, fp: &str, key: &str) {
    let claimed = sqlx::query(
        "UPDATE error_kinds SET linear_synced_at = NOW() \
         WHERE fingerprint = $1 AND (linear_synced_at IS NULL OR linear_synced_at < NOW() - INTERVAL '1 hour') \
         RETURNING kind, provider, message, count, app_versions, first_seen::TEXT AS first_seen, linear_issue_id",
    )
    .bind(fp)
    .fetch_optional(&state.db)
    .await;
    let Ok(Some(row)) = claimed else { return };
    let (kind, provider, message): (String, String, String) = (row.get("kind"), row.get("provider"), row.get("message"));
    let versions: Vec<String> = row.get("app_versions");
    let description =
        issue_description(&kind, &provider, &message, row.get("count"), &versions, &row.get::<String, _>("first_seen"));
    let linear = |query: &'static str, variables: Value| {
        state
            .http_client
            .post("https://api.linear.app/graphql")
            .header("Authorization", key)
            .timeout(Duration::from_secs(20))
            .json(&json!({ "query": query, "variables": variables }))
            .send()
    };
    let reply = |r: Result<reqwest::Response, reqwest::Error>| async move {
        match r {
            Ok(r) => r.json_capped::<Value>(http_body::API).await.unwrap_or(Value::Null),
            Err(_) => Value::Null,
        }
    };

    if let Some(issue_id) = row.get::<Option<String>, _>("linear_issue_id") {
        let out = reply(
            linear(
                "mutation($id:String!,$d:String!){issueUpdate(id:$id,input:{description:$d}){success}}",
                json!({ "id": issue_id, "d": description }),
            )
            .await,
        )
        .await;
        if out.pointer("/data/issueUpdate/success") != Some(&Value::Bool(true)) {
            tracing::warn!("linear issue update failed for error kind {fp}");
        }
        return;
    }

    let team_key = std::env::var("LINEAR_TEAM_KEY").ok().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "THE".into());
    let teams = reply(
        linear("query($k:String!){teams(filter:{key:{eq:$k}}){nodes{id}}}", json!({ "k": team_key.trim() })).await,
    )
    .await;
    let Some(team_id) = teams.pointer("/data/teams/nodes/0/id").and_then(Value::as_str).map(str::to_string) else {
        tracing::warn!("linear team {team_key} not found; error kind {fp} not filed");
        return;
    };
    let created = reply(
        linear(
            "mutation($t:String!,$title:String!,$d:String!){issueCreate(input:{teamId:$t,title:$title,description:$d}){issue{id url}}}",
            json!({ "t": team_id, "title": issue_title(&kind, &provider, &message), "d": description }),
        )
        .await,
    )
    .await;
    let issue = created.pointer("/data/issueCreate/issue");
    match (issue.and_then(|i| i["id"].as_str()), issue.and_then(|i| i["url"].as_str())) {
        (Some(id), Some(url)) => {
            let _ = sqlx::query("UPDATE error_kinds SET linear_issue_id = $2, linear_url = $3 WHERE fingerprint = $1")
                .bind(fp)
                .bind(id)
                .bind(url)
                .execute(&state.db)
                .await;
        }
        _ => tracing::warn!("linear issue create failed for error kind {fp}"),
    }
}

/// `GET /api/admin/errors`: kinds of error seen in the last 7 days.
pub async fn admin_list(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    ensure_owner_or_service(&state, &headers).await?;
    let rows = sqlx::query(
        "SELECT fingerprint, kind, provider, message, count, app_versions, first_seen, last_seen, linear_url \
         FROM error_kinds WHERE last_seen >= NOW() - INTERVAL '7 days' ORDER BY last_seen DESC LIMIT 200",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let kinds: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "fingerprint": r.get::<String, _>("fingerprint"),
                "kind": r.get::<String, _>("kind"),
                "provider": r.get::<String, _>("provider"),
                "message": r.get::<String, _>("message"),
                "count": r.get::<i64, _>("count"),
                "app_versions": r.get::<Vec<String>, _>("app_versions"),
                "first_seen": r.get::<chrono::DateTime<chrono::Utc>, _>("first_seen"),
                "last_seen": r.get::<chrono::DateTime<chrono::Utc>, _>("last_seen"),
                "linear_url": r.get::<Option<String>, _>("linear_url"),
            })
        })
        .collect();
    Ok(Json(json!({ "kinds": kinds, "filing": filing_key(std::env::var("LINEAR_API_KEY").ok()).is_some() })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_error_with_different_numbers_and_ids_groups_together() {
        let a = fingerprint("rate_limit", "OpenRouter", "429 after 1200ms (req 8f3a9c1d2e)");
        let b = fingerprint("rate_limit", "openrouter", "429 after 95ms (req 77c1b0aa41)");
        assert_eq!(a, b);
        assert_eq!(normalize("429 after 1200ms (req 8f3a9c1d2e)"), "# after #ms (req <id>");
    }

    #[test]
    fn different_kinds_providers_or_messages_stay_apart() {
        let base = fingerprint("provider_error", "DeepSeek", "502 bad gateway");
        assert_ne!(base, fingerprint("rate_limit", "DeepSeek", "502 bad gateway"));
        assert_ne!(base, fingerprint("provider_error", "OpenRouter", "502 bad gateway"));
        assert_ne!(base, fingerprint("provider_error", "DeepSeek", "connection reset"));
    }

    #[test]
    fn one_install_is_capped_per_hour() {
        let mut counts = HashMap::new();
        let now = Instant::now();
        for _ in 0..INSTALL_PER_HOUR {
            assert!(install_allowed(&mut counts, "i1", now));
        }
        assert!(!install_allowed(&mut counts, "i1", now));
        assert!(install_allowed(&mut counts, "i2", now), "other installs aren't affected");
        assert!(install_allowed(&mut counts, "i1", now + Duration::from_secs(3601)), "a new hour starts over");
    }

    #[test]
    fn without_a_linear_key_nothing_is_filed() {
        assert_eq!(filing_key(None), None);
        assert_eq!(filing_key(Some("  ".into())), None);
        assert_eq!(filing_key(Some("lin_api_x".into())).as_deref(), Some("lin_api_x"));
    }

    #[test]
    fn reports_are_checked() {
        let r = |kind: &str, message: usize| ErrorReport {
            kind: kind.into(),
            provider: "p".into(),
            message: "x".repeat(message),
            app_version: "0.7.0".into(),
            install_id: "i".into(),
        };
        assert!(check(&r("crash", 10)).is_ok());
        assert!(check(&r("anything", 10)).is_err());
        assert!(check(&r("crash", 601)).is_err());
    }

    #[test]
    fn markdown_cant_break_out() {
        assert_eq!(plain("Open`Router\n## hi](x)"), "OpenRouter hix");
        let line = one_line("a ```\n# injected\r\nb");
        assert!(!line.contains(['`', '\n', '\r']), "{line}");
    }

    #[test]
    fn floods_are_capped_and_one_install_never_files() {
        assert!(!over_new_kind_cap(NEW_KINDS_PER_DAY - 1));
        assert!(over_new_kind_cap(NEW_KINDS_PER_DAY));
        assert!(!ready_to_file(1));
        assert!(ready_to_file(2));
    }

    #[test]
    fn issue_text_has_count_and_versions() {
        let d = issue_description("rate_limit", "", "429", 7, &["0.7.0".into(), "0.7.1".into()], "2026-12-10");
        assert!(d.contains("Reports: 7") && d.contains("0.7.0, 0.7.1") && d.contains("Provider: none"));
        assert_eq!(issue_title("crash", "", "boom"), "App error · Crash: boom");
    }
}
