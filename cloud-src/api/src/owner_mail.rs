//! Emails to the owner: a problem report came in, or a new kind of error did.
//!
//! This server can't send mail; the sign-in server can. Both use one database,
//! so an email is a row here, and the sign-in server (auth/index.ts) sends and
//! deletes the rows, several at a time when a lot comes in. Without mail set
//! up the rows wait, and go after `KEEP_DAYS`.

use serde::Deserialize;
use sqlx::PgPool;

use super::AppState;

const KEEP_DAYS: i32 = 7;
/// Reports need no sign-in, so a flood of them must not fill the table.
const MAX_WAITING: i64 = 500;

pub async fn ensure_table(db: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS owner_mail (
            id BIGSERIAL PRIMARY KEY,
            recipients TEXT NOT NULL,
            subject TEXT NOT NULL,
            body TEXT NOT NULL,
            reply_to TEXT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        "#,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub struct Mail {
    pub subject: String,
    pub body: String,
    /// Who a reply goes to.
    pub reply_to: Option<String>,
}

/// Leaves the email for the sign-in server. A failure is only logged: the
/// report itself is saved, and that matters more.
pub async fn queue(state: &AppState, mail: Mail) {
    if state.owner_emails.is_empty() {
        return;
    }
    let saved = sqlx::query(
        "WITH old AS (DELETE FROM owner_mail WHERE created_at < NOW() - make_interval(days => $5)) \
         INSERT INTO owner_mail (recipients, subject, body, reply_to) \
         SELECT $1, $2, $3, $4 WHERE (SELECT COUNT(*) FROM owner_mail) < $6",
    )
    .bind(state.owner_emails.join(", "))
    .bind(&mail.subject)
    .bind(&mail.body)
    .bind(&mail.reply_to)
    .bind(KEEP_DAYS)
    .bind(MAX_WAITING)
    .execute(&state.db)
    .await;
    if let Err(e) = saved {
        tracing::error!("owner mail not queued: {e}");
    }
}

/// One plain address, or nothing: this ends up in an email header.
fn address(text: &str) -> Option<String> {
    let text = text.trim();
    let (name, domain) = text.split_once('@')?;
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "._%+-".contains(c));
    (text.len() <= 254 && plain(name) && plain(domain) && domain.contains('.')).then(|| text.to_string())
}

/// The words in a report's first file. Only these are read: the reply someone
/// reported isn't one of them, and anything of another shape counts as no words.
#[derive(Deserialize, Default)]
struct Said {
    note: Option<String>,
    reason: Option<String>,
    email: Option<String>,
    #[serde(rename = "where")]
    place: Option<String>,
}

/// Room for the longest reply the app reports (100,000 characters, any
/// alphabet). Anyone can send anything.
const MAX_SAID_BYTES: usize = 1_000_000;

fn said(kind: &str, first: &str) -> Said {
    if kind == "logs" || first.len() > MAX_SAID_BYTES {
        return Said::default();
    }
    serde_json::from_str(first).unwrap_or_default()
}

fn short(text: Option<String>) -> String {
    text.unwrap_or_default().trim().chars().take(2000).collect()
}

/// The email for a report from the app. `first` is its first file: the
/// person's own words. The logs, and the reply a person reported, stay in the
/// dashboard.
pub fn for_report(code: &str, kind: &str, first: &str, account: Option<&str>, app_version: &str, os: &str) -> Mail {
    let Said { note, reason, email, place } = said(kind, first);
    let (what, happened) = match kind {
        "problem" => ("Problem report", "Someone reported a problem."),
        "reply" => ("Reported reply", "Someone reported one of zWork's replies."),
        _ => ("Logs", "Someone sent their logs."),
    };
    let place = match short(place).as_str() {
        "sign-in" => ", from the sign-in screen",
        "crash" => ", from a page that crashed",
        "offline" => ", while zWork wasn't working",
        _ => "",
    };
    let from = address(account.unwrap_or("")).or_else(|| address(&short(email)));
    let mut body = vec![happened.to_string()];
    let said: Vec<String> = [short(reason), short(note)].into_iter().filter(|s| !s.is_empty()).collect();
    if !said.is_empty() {
        body.push(said.join("\n"));
    }
    body.push(match &from {
        Some(from) => format!("From: {from}{place}\nReply to this email to answer them."),
        None => format!("From: someone who left no email address{place}"),
    });
    body.push(format!("zWork {} on {}\nCode: {code}\nhttps://admin.tryzwork.app (Reports)", or_unknown(app_version), or_unknown(os)));
    Mail { subject: format!("{what} {code}"), body: body.join("\n\n"), reply_to: from }
}

/// The email for a kind of error that a second person has now run into.
pub fn for_error(title: &str, message: &str, versions: &[String]) -> Mail {
    Mail {
        subject: title.chars().take(120).collect(),
        body: format!(
            "A second person ran into this error. You get one email for each kind.\n\n{message}\n\nzWork {}\nhttps://admin.tryzwork.app (Health)",
            or_unknown(&versions.join(", ")),
        ),
        reply_to: None,
    }
}

fn or_unknown(text: &str) -> &str {
    if text.trim().is_empty() { "(unknown)" } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_says_who_what_and_where_without_the_logs() {
        let first = r#"{"note":"The window went black.","email":"ann@example.com","where":"sign-in"}"#;
        let mail = for_report("ZW-ABC234", "problem", first, None, "0.8.8", "windows");
        assert_eq!(mail.subject, "Problem report ZW-ABC234");
        assert_eq!(mail.reply_to.as_deref(), Some("ann@example.com"));
        assert_eq!(
            mail.body,
            "Someone reported a problem.\n\nThe window went black.\n\nFrom: ann@example.com, from the sign-in screen\n\
             Reply to this email to answer them.\n\nzWork 0.8.8 on windows\nCode: ZW-ABC234\nhttps://admin.tryzwork.app (Reports)"
        );
        // The account's address wins over a typed one.
        assert_eq!(for_report("c", "problem", first, Some("me@example.com"), "", "").reply_to.as_deref(), Some("me@example.com"));
    }

    #[test]
    fn a_reported_reply_keeps_its_text_out_of_the_email() {
        let first = r#"{"reason":"Wrong","note":"It made this up.","reply":"private words","model":"m"}"#;
        let mail = for_report("ZW-ABC234", "reply", first, None, "0.8.8", "macos");
        assert!(mail.body.contains("Wrong\nIt made this up.") && !mail.body.contains("private words"));
        let logs = for_report("ZW-ABC234", "logs", "secret log line", None, "0.8.8", "macos");
        assert!(!logs.body.contains("secret") && logs.subject.starts_with("Logs"));
    }

    #[test]
    fn anything_else_counts_as_no_words() {
        let long = format!(r#"{{"note":"{}"}}"#, "x".repeat(MAX_SAID_BYTES));
        for odd in ["", "not json", "[1]", r#"{"note":["a"]}"#, r#"{"note":null}"#, &"[".repeat(5000), &long] {
            let mail = for_report("ZW-ABC234", "problem", odd, None, "0.8.8", "macos");
            assert!(mail.body.starts_with("Someone reported a problem.\n\nFrom: someone who left no email address\n\n"), "{}", mail.body);
        }
    }

    #[test]
    fn only_one_plain_address_can_be_answered() {
        for bad in ["", "ann", "a@b", "a@b.c, d@e.f", "a@b.c\r\nBcc: d@e.f", "\"x\" <a@b.c>", "a@b@c.d"] {
            assert_eq!(address(bad), None, "{bad:?}");
        }
        assert_eq!(address(" ann.lee+x@mail.example.com ").as_deref(), Some("ann.lee+x@mail.example.com"));
    }
}
