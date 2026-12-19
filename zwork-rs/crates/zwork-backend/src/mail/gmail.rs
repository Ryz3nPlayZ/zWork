//! A small Gmail REST v1 client, read-only (`gmail.readonly`).
//!
//! Only the calls the cache needs: the profile (account address and the
//! current history id), message ids for a search, one message in full, and
//! the history of changes since a history id. `ZWORK_GMAIL_API_BASE` points
//! it at a local mock server in tests.

use crate::http_body::{self, CappedBody};
use base64::Engine;
use serde_json::Value;

use super::store::Message;

pub fn api_base() -> String {
    std::env::var("ZWORK_GMAIL_API_BASE")
        .unwrap_or_else(|_| "https://gmail.googleapis.com/gmail/v1/users/me".to_string())
        .trim_end_matches('/')
        .to_string()
}

#[derive(Debug)]
pub enum GmailError {
    /// The access token was refused: sign in again.
    Unauthorized,
    /// `history.list` no longer has this start point: resync from scratch.
    HistoryGone,
    Other(String),
}

impl std::fmt::Display for GmailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GmailError::Unauthorized => write!(f, "Gmail refused the sign-in"),
            GmailError::HistoryGone => write!(f, "Gmail's change history expired"),
            GmailError::Other(e) => write!(f, "{e}"),
        }
    }
}

fn client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_default()
        })
        .clone()
}

/// A refusal in words someone setting zWork up can act on. The two a first
/// run meets are the Gmail API being off in the Cloud project and a sign-in
/// that didn't include read access.
pub fn describe_error(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let message = v["error"]["message"].as_str().unwrap_or("").trim();
    let reason = v["error"]["errors"][0]["reason"].as_str().unwrap_or("");
    let state = v["error"]["status"].as_str().unwrap_or("");
    let disabled = reason == "accessNotConfigured"
        || state == "SERVICE_DISABLED"
        || message.contains("has not been used in project")
        || message.contains("it is disabled");
    if status == 403 && disabled {
        return "The Gmail API is turned off in zWork's Google Cloud project. Turn it on (APIs & Services, Library, Gmail API), wait a minute, then press Sync now.".into();
    }
    if status == 403 && (reason == "insufficientPermissions" || message.contains("insufficient authentication scopes")) {
        return "Google didn't give zWork read access to Gmail. Disconnect Gmail, connect again and leave the Gmail box ticked.".into();
    }
    let detail: String = if message.is_empty() { body.trim() } else { message }.chars().take(200).collect();
    if detail.is_empty() {
        format!("Gmail answered {status}.")
    } else {
        format!("Gmail answered {status}: {detail}")
    }
}

/// GET with the token, retrying rate limits and server errors with backoff.
async fn get(token: &str, path: &str, query: &[(&str, String)]) -> Result<Value, GmailError> {
    let url = format!("{}{}", api_base(), path);
    let mut delay = std::time::Duration::from_millis(500);
    for attempt in 0..5 {
        let res = client().get(&url).bearer_auth(token).query(query).send().await;
        let res = match res {
            Ok(r) => r,
            Err(e) if attempt < 4 => {
                tracing::debug!("gmail request failed, retrying: {e}");
                tokio::time::sleep(delay).await;
                delay *= 2;
                continue;
            }
            Err(e) => return Err(GmailError::Other(e.to_string())),
        };
        let status = res.status().as_u16();
        match status {
            200..=299 => return res.json_capped::<Value>(http_body::LARGE).await.map_err(|e| GmailError::Other(e.to_string())),
            401 => return Err(GmailError::Unauthorized),
            404 if path.starts_with("/history") => return Err(GmailError::HistoryGone),
            429 | 500..=599 if attempt < 4 => {
                let wait = res
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(std::time::Duration::from_secs)
                    .unwrap_or(delay);
                tokio::time::sleep(wait.min(std::time::Duration::from_secs(30))).await;
                delay *= 2;
            }
            _ => {
                let body = res.error_text().await;
                return Err(GmailError::Other(describe_error(status, &body)));
            }
        }
    }
    Err(GmailError::Other("Gmail kept refusing; try again later".into()))
}

pub struct Profile {
    pub email: String,
    pub history_id: String,
}

pub async fn profile(token: &str) -> Result<Profile, GmailError> {
    let v = get(token, "/profile", &[]).await?;
    Ok(Profile {
        email: v["emailAddress"].as_str().unwrap_or("").to_string(),
        history_id: json_id(&v["historyId"]),
    })
}

/// Message ids matching a Gmail search, newest first, up to `cap`.
pub async fn list_ids(token: &str, q: &str, cap: usize) -> Result<Vec<String>, GmailError> {
    let mut ids = Vec::new();
    let mut page: Option<String> = None;
    loop {
        let mut query = vec![("q", q.to_string()), ("maxResults", "500".to_string())];
        if let Some(p) = &page {
            query.push(("pageToken", p.clone()));
        }
        let v = get(token, "/messages", &query).await?;
        for m in v["messages"].as_array().into_iter().flatten() {
            if let Some(id) = m["id"].as_str() {
                ids.push(id.to_string());
            }
        }
        page = v["nextPageToken"].as_str().map(str::to_string);
        if page.is_none() || ids.len() >= cap {
            break;
        }
    }
    ids.truncate(cap);
    Ok(ids)
}

pub async fn get_message(token: &str, id: &str) -> Result<Message, GmailError> {
    let v = get(token, &format!("/messages/{id}"), &[("format", "full".to_string())]).await?;
    Ok(parse_message(&v))
}

/// What changed since a history id.
#[derive(Debug, Default)]
pub struct Changes {
    pub added: Vec<String>,
    pub deleted: Vec<String>,
    /// Message id and its labels after the change.
    pub relabeled: Vec<(String, Vec<String>)>,
    pub history_id: String,
}

pub async fn history(token: &str, start: &str) -> Result<Changes, GmailError> {
    let mut out = Changes { history_id: start.to_string(), ..Default::default() };
    let mut page: Option<String> = None;
    loop {
        let mut query = vec![("startHistoryId", start.to_string()), ("maxResults", "500".to_string())];
        if let Some(p) = &page {
            query.push(("pageToken", p.clone()));
        }
        let v = get(token, "/history", &query).await?;
        for h in v["history"].as_array().into_iter().flatten() {
            for a in h["messagesAdded"].as_array().into_iter().flatten() {
                if let Some(id) = a["message"]["id"].as_str() {
                    out.added.push(id.to_string());
                }
            }
            for d in h["messagesDeleted"].as_array().into_iter().flatten() {
                if let Some(id) = d["message"]["id"].as_str() {
                    out.deleted.push(id.to_string());
                }
            }
            for key in ["labelsAdded", "labelsRemoved"] {
                for l in h[key].as_array().into_iter().flatten() {
                    if let Some(id) = l["message"]["id"].as_str() {
                        let labels = string_list(&l["message"]["labelIds"]);
                        out.relabeled.push((id.to_string(), labels));
                    }
                }
            }
        }
        if let Some(id) = v.get("historyId") {
            let id = json_id(id);
            if !id.is_empty() {
                out.history_id = id;
            }
        }
        page = v["nextPageToken"].as_str().map(str::to_string);
        if page.is_none() {
            break;
        }
    }
    Ok(out)
}

fn json_id(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn string_list(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

// ─── Parsing ─────────────────────────────────────────────────────────────────

/// Cap on a stored body: enough for any real message, not a 5 MB newsletter.
const MAX_BODY_CHARS: usize = 20_000;

pub fn parse_message(v: &Value) -> Message {
    let headers = v["payload"]["headers"].as_array().cloned().unwrap_or_default();
    let header = |name: &str| -> String {
        headers
            .iter()
            .find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .and_then(|h| h["value"].as_str())
            .unwrap_or("")
            .to_string()
    };
    let (from_name, from_addr) = parse_address(&header("From"));
    let date_ms = v["internalDate"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| v["internalDate"].as_i64())
        .unwrap_or(0);
    let mut body = extract_body(&v["payload"]);
    if body.chars().count() > MAX_BODY_CHARS {
        body = body.chars().take(MAX_BODY_CHARS).collect::<String>() + "\n…";
    }
    Message {
        id: v["id"].as_str().unwrap_or("").to_string(),
        thread_id: v["threadId"].as_str().unwrap_or("").to_string(),
        from_name,
        from_addr,
        to: split_addresses(&header("To")),
        cc: split_addresses(&header("Cc")),
        subject: header("Subject"),
        snippet: html_unescape(v["snippet"].as_str().unwrap_or("")),
        body,
        date_ms,
        labels: string_list(&v["labelIds"]),
        message_id_header: header("Message-ID"),
    }
}

/// "Ana Diaz <ana@acme.com>" → ("Ana Diaz", "ana@acme.com").
pub fn parse_address(raw: &str) -> (String, String) {
    let raw = raw.trim();
    if let (Some(open), Some(close)) = (raw.rfind('<'), raw.rfind('>')) {
        if open < close {
            let name = raw[..open].trim().trim_matches('"').trim().to_string();
            let addr = raw[open + 1..close].trim().to_lowercase();
            return (name, addr);
        }
    }
    (String::new(), raw.trim_matches('"').to_lowercase())
}

/// Split a To/Cc header into bare addresses, minding commas inside quoted names.
pub fn split_addresses(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut angle = false;
    for c in raw.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' => angle = true,
            '>' => angle = false,
            ',' if !quoted && !angle => {
                parts.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    parts.push(current);
    parts
        .iter()
        .map(|p| parse_address(p).1)
        .filter(|a| a.contains('@'))
        .collect()
}

fn decode_data(data: &str) -> String {
    let cleaned: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cleaned.trim_end_matches('='))
        .unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The readable text of a message: the first text/plain part, else the first
/// text/html part turned into text. Attachments are skipped.
fn extract_body(payload: &Value) -> String {
    fn find(part: &Value, mime: &str) -> Option<String> {
        let is_attachment = part["filename"].as_str().is_some_and(|f| !f.is_empty());
        if !is_attachment && part["mimeType"].as_str() == Some(mime) {
            if let Some(data) = part["body"]["data"].as_str() {
                return Some(decode_data(data));
            }
        }
        for p in part["parts"].as_array().into_iter().flatten() {
            if let Some(found) = find(p, mime) {
                return Some(found);
            }
        }
        None
    }
    if let Some(text) = find(payload, "text/plain") {
        return tidy(&text);
    }
    if let Some(html) = find(payload, "text/html") {
        return tidy(&html_to_text(&html));
    }
    String::new()
}

fn html_to_text(html: &str) -> String {
    htmd::HtmlToMarkdown::builder()
        .skip_tags(vec!["script", "style", "head", "img"])
        .build()
        .convert(html)
        .unwrap_or_else(|_| html.to_string())
}

/// Normalise line endings and squeeze long runs of blank lines.
fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

fn html_unescape(s: &str) -> String {
    s.replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn explains_the_refusals_a_first_run_meets() {
        let off = r#"{"error":{"code":403,"message":"Gmail API has not been used in project 123 before or it is disabled.","errors":[{"reason":"accessNotConfigured"}],"status":"PERMISSION_DENIED"}}"#;
        assert!(describe_error(403, off).starts_with("The Gmail API is turned off"));
        let scope = r#"{"error":{"code":403,"message":"Request had insufficient authentication scopes.","errors":[{"reason":"insufficientPermissions"}]}}"#;
        assert!(describe_error(403, scope).starts_with("Google didn't give zWork read access"));
        assert_eq!(describe_error(400, r#"{"error":{"message":"Invalid id"}}"#), "Gmail answered 400: Invalid id");
        assert_eq!(describe_error(502, ""), "Gmail answered 502.");
    }

    fn b64(s: &str) -> String {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s)
    }

    #[test]
    fn parses_a_multipart_message() {
        let v = json!({
            "id": "m1", "threadId": "t1", "internalDate": "1700000000000",
            "labelIds": ["INBOX", "UNREAD"], "snippet": "Can we move it to Thursday&#39;s slot?",
            "payload": {
                "mimeType": "multipart/alternative",
                "headers": [
                    { "name": "From", "value": "\"Diaz, Ana\" <Ana@Acme.com>" },
                    { "name": "To", "value": "Me <me@example.com>, \"Lee, Bo\" <bo@acme.com>" },
                    { "name": "Subject", "value": "Planning sync" },
                    { "name": "Message-ID", "value": "<abc@mail.acme.com>" }
                ],
                "parts": [
                    { "mimeType": "text/html", "body": { "data": b64("<p>Hi <b>there</b></p>") } },
                    { "mimeType": "text/plain", "body": { "data": b64("Hi there,\r\n\r\n\r\n\r\nCan we move it?") } },
                    { "mimeType": "application/pdf", "filename": "deck.pdf", "body": { "attachmentId": "x" } }
                ]
            }
        });
        let m = parse_message(&v);
        assert_eq!((m.from_name.as_str(), m.from_addr.as_str()), ("Diaz, Ana", "ana@acme.com"));
        assert_eq!(m.to, vec!["me@example.com", "bo@acme.com"]);
        assert_eq!(m.subject, "Planning sync");
        assert_eq!(m.body, "Hi there,\n\nCan we move it?");
        assert_eq!(m.date_ms, 1_700_000_000_000);
        assert!(m.unread());
        assert_eq!(m.snippet, "Can we move it to Thursday's slot?");
        assert_eq!(m.message_id_header, "<abc@mail.acme.com>");
    }

    #[test]
    fn falls_back_to_html() {
        let v = json!({
            "id": "m2", "threadId": "t2", "internalDate": "1",
            "payload": { "mimeType": "text/html", "headers": [], "body": { "data": b64("<h1>Sale</h1><p>All <i>50%</i> off</p><script>x()</script>") } }
        });
        let body = parse_message(&v).body;
        assert!(body.contains("Sale") && body.contains("50%") && !body.contains("x()"), "{body}");
    }

    #[test]
    fn bare_addresses() {
        assert_eq!(parse_address("bob@acme.com"), (String::new(), "bob@acme.com".into()));
        assert!(split_addresses("undisclosed-recipients:;").is_empty());
    }
}
