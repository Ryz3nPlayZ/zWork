//! The on-device mail cache: one SQLite file at `ZWORK_HOME/mail/cache.sqlite`.
//!
//! Holds the last 90 days of the user's Gmail (bodies as plain text) so the
//! Today page, the mail view and the agent read mail without a network call.
//! A connection is opened per call: SQLite opens in microseconds, and it keeps
//! tests (which move `ZWORK_HOME`) from sharing a stale handle.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Keep at most this many messages; the oldest go first.
pub const MAX_MESSAGES: usize = 5_000;
/// How far back the cache reaches.
pub const RETENTION_DAYS: i64 = 90;

/// Schema steps in order; see `sqlite_schema`. Add new steps at the end.
const MIGRATIONS: &[&str] = &[SCHEMA];

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    from_name TEXT NOT NULL DEFAULT '',
    from_addr TEXT NOT NULL DEFAULT '',
    to_addrs TEXT NOT NULL DEFAULT '',
    cc_addrs TEXT NOT NULL DEFAULT '',
    subject TEXT NOT NULL DEFAULT '',
    snippet TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    date_ms INTEGER NOT NULL DEFAULT 0,
    labels TEXT NOT NULL DEFAULT '',
    message_id_header TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS messages_thread ON messages(thread_id);
CREATE INDEX IF NOT EXISTS messages_date ON messages(date_ms);
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(id UNINDEXED, subject, sender, recipients, body);
";

/// One cached message. `labels` are Gmail label ids (INBOX, UNREAD, SENT…).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Message {
    pub id: String,
    pub thread_id: String,
    pub from_name: String,
    pub from_addr: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub snippet: String,
    pub body: String,
    pub date_ms: i64,
    pub labels: Vec<String>,
    /// The RFC 822 Message-ID header, for threading a reply.
    #[serde(default)]
    pub message_id_header: String,
}

impl Message {
    pub fn has_label(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
    }
    pub fn unread(&self) -> bool {
        self.has_label("UNREAD")
    }
}

/// A message without its body, for lists.
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub id: String,
    pub thread_id: String,
    pub from_name: String,
    pub from_addr: String,
    pub to: Vec<String>,
    pub subject: String,
    pub snippet: String,
    pub date_ms: i64,
    pub unread: bool,
    pub labels: Vec<String>,
    /// Messages in the thread that the cache holds.
    pub thread_count: i64,
}

pub fn path() -> PathBuf {
    let dir = crate::paths::home_dir().join("mail");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("cache.sqlite")
}

fn open() -> Result<Connection, String> {
    let mut conn = Connection::open(path()).map_err(|e| e.to_string())?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
    conn.pragma_update(None, "journal_mode", "WAL").map_err(|e| e.to_string())?;
    crate::sqlite_schema::migrate(&mut conn, "mail cache", MIGRATIONS)?;
    Ok(conn)
}

fn join(list: &[String]) -> String {
    list.join("\u{1f}")
}

fn split(s: String) -> Vec<String> {
    if s.is_empty() { Vec::new() } else { s.split('\u{1f}').map(str::to_string).collect() }
}

fn row_to_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
    Ok(Message {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        from_name: row.get(2)?,
        from_addr: row.get(3)?,
        to: split(row.get(4)?),
        cc: split(row.get(5)?),
        subject: row.get(6)?,
        snippet: row.get(7)?,
        body: row.get(8)?,
        date_ms: row.get(9)?,
        labels: split(row.get(10)?),
        message_id_header: row.get(11)?,
    })
}

const MESSAGE_COLS: &str =
    "id, thread_id, from_name, from_addr, to_addrs, cc_addrs, subject, snippet, body, date_ms, labels, message_id_header";

// ─── Meta ────────────────────────────────────────────────────────────────────

pub fn meta_get(key: &str) -> Option<String> {
    let conn = open().ok()?;
    conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

pub fn meta_set(key: &str, value: &str) -> Result<(), String> {
    let conn = open()?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// ─── Writes ──────────────────────────────────────────────────────────────────

pub fn upsert(messages: &[Message]) -> Result<usize, String> {
    if messages.is_empty() {
        return Ok(0);
    }
    let mut conn = open()?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for m in messages {
        tx.execute(
            &format!(
                "INSERT INTO messages ({MESSAGE_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET thread_id = excluded.thread_id, from_name = excluded.from_name,
                 from_addr = excluded.from_addr, to_addrs = excluded.to_addrs, cc_addrs = excluded.cc_addrs,
                 subject = excluded.subject, snippet = excluded.snippet, body = excluded.body,
                 date_ms = excluded.date_ms, labels = excluded.labels, message_id_header = excluded.message_id_header"
            ),
            params![
                m.id,
                m.thread_id,
                m.from_name,
                m.from_addr,
                join(&m.to),
                join(&m.cc),
                m.subject,
                m.snippet,
                m.body,
                m.date_ms,
                join(&m.labels),
                m.message_id_header
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM messages_fts WHERE id = ?1", params![m.id]).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO messages_fts (id, subject, sender, recipients, body) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                m.id,
                m.subject,
                format!("{} {}", m.from_name, m.from_addr),
                format!("{} {}", m.to.join(" "), m.cc.join(" ")),
                m.body
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(messages.len())
}

pub fn delete(ids: &[String]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut conn = open()?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for id in ids {
        tx.execute("DELETE FROM messages WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM messages_fts WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

/// Replace a message's labels (read/unread, archived, starred) without
/// fetching it again.
pub fn set_labels(id: &str, labels: &[String]) -> Result<bool, String> {
    let conn = open()?;
    let n = conn
        .execute("UPDATE messages SET labels = ?2 WHERE id = ?1", params![id, join(labels)])
        .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

/// Drop what is older than the retention window, then the oldest past the cap.
pub fn prune(now_ms: i64) -> Result<usize, String> {
    let cutoff = now_ms - RETENTION_DAYS * 24 * 3600 * 1000;
    let conn = open()?;
    let mut ids: Vec<String> = Vec::new();
    {
        let mut stmt = conn
            .prepare("SELECT id FROM messages WHERE date_ms < ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![cutoff], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        ids.extend(rows.flatten());
        let mut stmt = conn
            .prepare("SELECT id FROM messages ORDER BY date_ms DESC LIMIT -1 OFFSET ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![MAX_MESSAGES as i64], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        ids.extend(rows.flatten());
    }
    drop(conn);
    ids.sort();
    ids.dedup();
    let n = ids.len();
    delete(&ids)?;
    Ok(n)
}

/// Delete the whole cache, account details included.
pub fn clear() -> Result<(), String> {
    let p = path();
    let mut removed = true;
    for suffix in ["", "-wal", "-shm"] {
        let f = PathBuf::from(format!("{}{suffix}", p.display()));
        if f.exists() && std::fs::remove_file(&f).is_err() {
            removed = false;
        }
    }
    if removed {
        return Ok(());
    }
    // Windows won't delete a file another connection still has open (a sync
    // mid-write): empty it instead, so nothing of the mail stays behind.
    let conn = open()?;
    conn.execute_batch("DELETE FROM messages; DELETE FROM messages_fts; DELETE FROM meta; VACUUM;")
        .map_err(|e| e.to_string())
}

// ─── Reads ───────────────────────────────────────────────────────────────────

pub fn count() -> i64 {
    open()
        .and_then(|c| c.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).map_err(|e| e.to_string()))
        .unwrap_or(0)
}

pub fn has(id: &str) -> bool {
    open()
        .ok()
        .and_then(|c| c.query_row("SELECT 1 FROM messages WHERE id = ?1", params![id], |_| Ok(())).optional().ok().flatten())
        .is_some()
}

pub fn get(id: &str) -> Option<Message> {
    let conn = open().ok()?;
    conn.query_row(&format!("SELECT {MESSAGE_COLS} FROM messages WHERE id = ?1"), params![id], row_to_message)
        .optional()
        .ok()
        .flatten()
}

/// Every cached message in a thread, oldest first.
pub fn thread(thread_id: &str) -> Vec<Message> {
    let Ok(conn) = open() else { return Vec::new() };
    let Ok(mut stmt) =
        conn.prepare(&format!("SELECT {MESSAGE_COLS} FROM messages WHERE thread_id = ?1 ORDER BY date_ms ASC"))
    else {
        return Vec::new();
    };
    stmt.query_map(params![thread_id], row_to_message)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// Messages since `since_ms`, newest first. Used by the Today heuristics.
pub fn since(since_ms: i64, limit: usize) -> Vec<Message> {
    since_cols(MESSAGE_COLS, since_ms, limit)
}

/// [`since`] with every `body` left empty, for scans that only need headers.
pub fn since_without_body(since_ms: i64, limit: usize) -> Vec<Message> {
    since_cols(&MESSAGE_COLS.replace(" body,", " '' AS body,"), since_ms, limit)
}

fn since_cols(cols: &str, since_ms: i64, limit: usize) -> Vec<Message> {
    let Ok(conn) = open() else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare(&format!(
        "SELECT {cols} FROM messages WHERE date_ms >= ?1 ORDER BY date_ms DESC LIMIT ?2"
    )) else {
        return Vec::new();
    };
    stmt.query_map(params![since_ms, limit as i64], row_to_message)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// Turn free text into an FTS5 query: every word must appear (prefix match),
/// with FTS syntax characters dropped so user text can't break the query.
pub fn fts_query(text: &str) -> String {
    text.split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric() || matches!(c, '@' | '.' | '_' | '-')).collect::<String>())
        .map(|w| w.trim_matches(|c: char| matches!(c, '.' | '-' | '_')).to_string())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{}\"*", w.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct Filter {
    /// Free text: words in subject, people, or body.
    #[serde(default)]
    pub q: Option<String>,
    /// "inbox" | "unread" | "sent" | "all" (default inbox).
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    /// Page through results: only messages older than this.
    #[serde(default)]
    pub before_ms: Option<i64>,
}

/// One row per thread (its newest matching message), newest first.
pub fn list(filter: &Filter) -> Vec<Summary> {
    let Ok(conn) = open() else { return Vec::new() };
    let limit = filter.limit.unwrap_or(50).clamp(1, 200) as i64;
    let before = filter.before_ms.unwrap_or(i64::MAX);
    let folder_clause = match filter.folder.as_deref().unwrap_or("inbox") {
        "all" => "",
        "unread" => " AND instr(m.labels, 'UNREAD') > 0",
        "sent" => " AND instr(m.labels, 'SENT') > 0",
        _ => " AND instr(m.labels, 'INBOX') > 0",
    };
    let q = filter.q.as_deref().map(fts_query).unwrap_or_default();
    let (sql, use_fts) = if q.is_empty() {
        (
            format!(
                "SELECT m.id, m.thread_id, m.from_name, m.from_addr, m.subject, m.snippet, m.date_ms, m.labels,
                        (SELECT COUNT(*) FROM messages t WHERE t.thread_id = m.thread_id), m.to_addrs
                 FROM messages m
                 WHERE m.date_ms < ?1{folder_clause}
                   AND m.date_ms = (SELECT MAX(x.date_ms) FROM messages x WHERE x.thread_id = m.thread_id{x_clause})
                 ORDER BY m.date_ms DESC LIMIT ?2",
                x_clause = folder_clause.replace("m.labels", "x.labels"),
            ),
            false,
        )
    } else {
        (
            format!(
                "SELECT m.id, m.thread_id, m.from_name, m.from_addr, m.subject, m.snippet, m.date_ms, m.labels,
                        (SELECT COUNT(*) FROM messages t WHERE t.thread_id = m.thread_id), m.to_addrs
                 FROM messages_fts f JOIN messages m ON m.id = f.id
                 WHERE messages_fts MATCH ?3 AND m.date_ms < ?1{folder_clause}
                 ORDER BY m.date_ms DESC LIMIT ?2"
            ),
            true,
        )
    };
    let Ok(mut stmt) = conn.prepare(&sql) else { return Vec::new() };
    let map = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Summary> {
        let labels = split(r.get(7)?);
        Ok(Summary {
            id: r.get(0)?,
            thread_id: r.get(1)?,
            from_name: r.get(2)?,
            from_addr: r.get(3)?,
            subject: r.get(4)?,
            snippet: r.get(5)?,
            date_ms: r.get(6)?,
            unread: labels.iter().any(|l| l == "UNREAD"),
            labels,
            thread_count: r.get(8)?,
            to: split(r.get(9)?),
        })
    };
    let rows: Vec<Summary> = if use_fts {
        stmt.query_map(params![before, limit * 4, q], map).map(|r| r.flatten().collect()).unwrap_or_default()
    } else {
        stmt.query_map(params![before, limit], map).map(|r| r.flatten().collect()).unwrap_or_default()
    };
    // A search can hit several messages of one thread: keep the newest.
    let mut seen = std::collections::HashSet::new();
    rows.into_iter().filter(|s| seen.insert(s.thread_id.clone())).take(limit as usize).collect()
}

/// Messages to or from any of these addresses in the last `days`, newest
/// first. The Today page uses it to put a meeting's recent mail beside it.
pub fn with_people(addrs: &[String], days: i64, now_ms: i64, limit: usize) -> Vec<Summary> {
    let addrs: Vec<String> = addrs.iter().map(|a| a.trim().to_lowercase()).filter(|a| a.contains('@')).collect();
    if addrs.is_empty() {
        return Vec::new();
    }
    let since = now_ms - days * 24 * 3600 * 1000;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for m in self::since(since, 2_000) {
        let hit = addrs.iter().any(|a| {
            m.from_addr.to_lowercase() == *a
                || m.to.iter().chain(m.cc.iter()).any(|t| t.to_lowercase().contains(a.as_str()))
        });
        if hit && seen.insert(m.thread_id.clone()) {
            out.push(summary_of(&m, 0));
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

pub fn summary_of(m: &Message, thread_count: i64) -> Summary {
    Summary {
        id: m.id.clone(),
        thread_id: m.thread_id.clone(),
        from_name: m.from_name.clone(),
        from_addr: m.from_addr.clone(),
        to: m.to.clone(),
        subject: m.subject.clone(),
        snippet: m.snippet.clone(),
        date_ms: m.date_ms,
        unread: m.unread(),
        labels: m.labels.clone(),
        thread_count,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample(id: &str, thread: &str, from: &str, subject: &str, body: &str, date_ms: i64, labels: &[&str]) -> Message {
        Message {
            id: id.into(),
            thread_id: thread.into(),
            from_name: from.split('@').next().unwrap_or("").into(),
            from_addr: from.into(),
            to: vec!["me@example.com".into()],
            cc: vec![],
            subject: subject.into(),
            snippet: body.chars().take(80).collect(),
            body: body.into(),
            date_ms,
            labels: labels.iter().map(|s| s.to_string()).collect(),
            message_id_header: format!("<{id}@example.com>"),
        }
    }

    #[test]
    fn cache_round_trip_search_prune_and_clear() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("ZWORK_HOME");
        let home = std::env::temp_dir().join(format!("zwork-mail-store-{}", uuid::Uuid::new_v4()));
        std::env::set_var("ZWORK_HOME", &home);

        let now = 1_800_000_000_000i64;
        let day = 24 * 3600 * 1000;
        upsert(&[
            sample("a1", "t1", "ana@acme.com", "Budget review", "Can you send the Q3 numbers?", now - day, &["INBOX", "UNREAD"]),
            sample("a2", "t1", "me@example.com", "Re: Budget review", "Sure, attached.", now - day / 2, &["SENT"]),
            sample("b1", "t2", "news@shop.com", "Big sale", "Everything is 50% off", now - 2 * day, &["INBOX", "CATEGORY_PROMOTIONS"]),
            sample("old", "t3", "bob@acme.com", "Ancient", "From long ago", now - 120 * day, &["INBOX"]),
        ])
        .unwrap();
        assert_eq!(count(), 4);

        // Search finds by body word and by sender, one row per thread.
        let hits = list(&Filter { q: Some("q3 numbers".into()), folder: Some("all".into()), ..Default::default() });
        assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), vec!["a1"]);
        let hits = list(&Filter { q: Some("acme".into()), folder: Some("all".into()), ..Default::default() });
        assert_eq!(hits.len(), 2, "ana's and bob's threads");
        // FTS syntax in user text does not break the query.
        assert!(list(&Filter { q: Some("\"budget* OR (".into()), ..Default::default() }).len() <= 1);

        // Inbox shows each thread once, newest inbox message first.
        let inbox = list(&Filter::default());
        assert_eq!(inbox.iter().map(|h| h.thread_id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2", "t3"]);
        assert_eq!(inbox[0].thread_count, 2);

        assert_eq!(thread("t1").iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["a1", "a2"]);
        assert!(set_labels("a1", &["INBOX".into()]).unwrap());
        assert!(!get("a1").unwrap().unread());

        let people = with_people(&["ana@acme.com".into()], 30, now, 5);
        assert_eq!(people.len(), 1);

        // Older than 90 days goes.
        assert_eq!(prune(now).unwrap(), 1);
        assert!(!has("old"));
        assert!(list(&Filter { q: Some("ancient".into()), folder: Some("all".into()), ..Default::default() }).is_empty());

        meta_set("history_id", "42").unwrap();
        assert_eq!(meta_get("history_id").as_deref(), Some("42"));
        clear().unwrap();
        assert_eq!(count(), 0);
        assert_eq!(meta_get("history_id"), None);

        let _ = std::fs::remove_dir_all(&home);
        match prev {
            Some(p) => std::env::set_var("ZWORK_HOME", p),
            None => std::env::remove_var("ZWORK_HOME"),
        }
    }
}
