//! Composio integration: connect user apps (Gmail, Calendar, Slack, …) and
//! expose their actions as tools prefixed `composio__`.
//!
//! All Composio API calls are proxied through the zWork cloud server
//! (api.tryzwork.app) so the platform API key never touches the client. The
//! local sidecar only forwards the user's `zwork_router` bearer token — the
//! cloud service (`cloud-src/api`) owns the real Composio SDK interaction.

use crate::http_body::{self, CappedBody};
use serde_json::{json, Value};
use std::time::Duration;

/// Prefix for every Composio-exposed tool name.
pub const TOOL_PREFIX: &str = "composio__";

/// Base URL for the zWork cloud Composio proxy. Overridable for dev/test.
fn cloud_base() -> String {
    std::env::var("ZWORK_CLOUD_API_BASE")
        .unwrap_or_else(|_| "https://api.tryzwork.app/api/composio".to_string())
}

/// Load the zWork cloud auth token from persisted settings.
fn cloud_token() -> String {
    let s = crate::settings::load();
    s.api_keys.get("zwork_router").cloned().unwrap_or_default()
}

/// A configured reqwest client with the user's bearer token attached.
/// Returns `None` when there is no token to send (caller should report
/// "not configured" rather than making an unauthenticated request).
fn authed_client() -> Option<reqwest::Client> {
    let token = cloud_token();
    if token.is_empty() {
        return None;
    }
    let mut headers = reqwest::header::HeaderMap::new();
    if let Ok(v) = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token)) {
        headers.insert(reqwest::header::AUTHORIZATION, v);
    }
    reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(30))
        .build()
        .ok()
}

/// Whether Composio is reachable for this user — i.e. a cloud token exists.
pub fn is_configured() -> bool {
    !cloud_token().is_empty()
}

/// `GET /status` → full status block echoed to the Connectors UI.
pub async fn status() -> Value {
    // Unconfigured users still get a well-formed payload so the frontend can
    // render the grid and prompt for setup.
    if !is_configured() {
        return json!({
            "enabled": false,
            "configured": false,
            "available": false,
            "connected_apps": [],
            "tool_count": 0,
            "user_id": "",
        });
    }
    let client = match authed_client() {
        Some(c) => c,
        None => {
            return json!({
                "enabled": false, "configured": false, "available": false,
                "connected_apps": [], "tool_count": 0, "user_id": "",
            })
        }
    };
    match client.get(format!("{}/status", cloud_base())).send().await {
        Ok(resp) if resp.status().is_success() => resp.json_capped::<Value>(http_body::API).await.unwrap_or_else(|_| {
            json!({
                "enabled": true, "configured": true, "available": true,
                "connected_apps": [], "tool_count": 0, "user_id": "",
            })
        }),
        _ => json!({
            "enabled": true, "configured": true, "available": false,
            "connected_apps": [], "tool_count": 0, "user_id": "",
        }),
    }
}

/// `GET /accounts` → `{ "accounts": [...] }`.
pub async fn accounts() -> Value {
    let Some(client) = authed_client() else {
        return json!({ "accounts": [] });
    };
    match client
        .get(format!("{}/accounts", cloud_base()))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => resp
            .json_capped::<Value>(http_body::API)
            .await
            .unwrap_or_else(|_| json!({ "accounts": [] })),
        _ => json!({ "accounts": [] }),
    }
}

/// `POST /connect` with `{ "app": <name> }` → `{ "url": <oauth redirect> }`.
///
/// Errors are surfaced as a human-readable `String` so the route handler can
/// turn them into a 4xx with a useful message.
pub async fn connect(app: &str) -> Result<Value, String> {
    let client = authed_client()
        .ok_or_else(|| "Sign in to zWork Cloud to connect integrations.".to_string())?;
    let resp = client
        .post(format!("{}/connect", cloud_base()))
        .json(&json!({ "app": app }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach zWork Cloud: {}", e))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.error_text().await;
        // Translate the cloud's structured errors into a user-facing message.
        if status.as_u16() == 404 || body.contains("auth_config_not_found") {
            return Err(format!(
                "{} is not yet configured. Please contact support to enable this integration.",
                app
            ));
        }
        return Err(format!(
            "Failed to get connect link for {}: {} {}",
            app,
            status.as_u16(),
            body.chars().take(200).collect::<String>()
        ));
    }
    resp.json_capped::<Value>(http_body::SMALL)
        .await
        .map_err(|e| format!("Invalid response from zWork Cloud: {}", e))
}

/// `POST /disconnect` with `{ "app": <name> }` → `{ "ok": true, "connected_apps": [...] }`.
pub async fn disconnect(app: &str) -> Result<Value, String> {
    let client = authed_client()
        .ok_or_else(|| "Sign in to zWork Cloud to manage integrations.".to_string())?;
    let resp = client
        .post(format!("{}/disconnect", cloud_base()))
        .json(&json!({ "app": app }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach zWork Cloud: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Failed to disconnect {}: {}",
            app,
            resp.status().as_u16()
        ));
    }
    resp.json_capped::<Value>(http_body::SMALL)
        .await
        .map_err(|e| format!("Invalid response from zWork Cloud: {}", e))
}

/// True when a connector action only looks at data. Anything unrecognised
/// counts as a change, so a new action asks first instead of acting silently.
pub fn is_read_only_action(prefixed_name: &str) -> bool {
    const READS: &[&str] = &["FETCH", "GET", "LIST", "SEARCH", "FIND", "READ", "QUERY", "RETRIEVE", "LOOKUP"];
    const WRITES: &[&str] = &[
        "SEND", "REPLY", "FORWARD", "CREATE", "ADD", "INSERT", "UPDATE", "EDIT", "MODIFY", "PATCH", "SET",
        "REPLACE", "DELETE", "REMOVE", "TRASH", "ARCHIVE", "MOVE", "POST", "SHARE", "INVITE", "UPLOAD",
        "MARK", "MERGE", "RUN", "EXECUTE", "SUBMIT", "APPROVE", "TRIGGER", "STAR", "ASSIGN",
        "PUBLISH", "CANCEL", "CLOSE", "COPY", "IMPORT", "EXPORT", "SYNC", "ENABLE", "DISABLE",
        "ACCEPT", "DECLINE", "REJECT", "RESTORE", "UNDO", "PIN", "LOCK", "UNLOCK", "TRANSFER", "PAY",
        "SAVE", "START", "STOP", "RESTART", "RESET", "RENAME", "TOGGLE", "FOLLOW", "UNFOLLOW", "SUBSCRIBE",
        "UNSUBSCRIBE", "COMMENT", "REACT", "LIKE", "INVOKE", "CALL", "PUT", "SCHEDULE", "DUPLICATE",
        "REVOKE", "BLOCK", "MUTE", "KICK", "BAN",
    ];
    let slug = prefixed_name.strip_prefix(TOOL_PREFIX).unwrap_or(prefixed_name);
    let words: Vec<&str> = slug.split('_').collect();
    words.iter().any(|w| READS.contains(w)) && !words.iter().any(|w| WRITES.contains(w))
}

/// What the user reads before approving a connector action: the action, then
/// every field it will send, shortest first so "To" and "Subject" sit above
/// the message body.
pub fn describe_action(prefixed_name: &str, params: &Value) -> String {
    let slug = prefixed_name.strip_prefix(TOOL_PREFIX).unwrap_or(prefixed_name);
    let (app, action) = split_action(slug);
    let mut fields: Vec<(String, String)> = params
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let text = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
                _ => return None,
            };
            if text.trim().is_empty() || key == "user_id" {
                return None;
            }
            Some((capitalise(&key.replace('_', " ")), text))
        })
        .collect();
    fields.sort_by_key(|(_, text)| text.len());
    let mut out = format!("{app}: {}", action.replace('_', " ").to_lowercase());
    for (label, text) in fields {
        let shown: String = text.chars().take(2000).collect();
        let cut = if text.chars().count() > 2000 { "…" } else { "" };
        out.push_str(&format!("\n{label}: {shown}{cut}"));
    }
    out
}

/// `MICROSOFT_TEAMS_SEND_MESSAGE` -> ("Microsoft Teams", "SEND_MESSAGE"), for the
/// labels people read in step rows and approvals.
pub fn split_action(slug: &str) -> (String, &str) {
    const NAMES: &[(&str, &str)] = &[
        ("MICROSOFT_TEAMS_", "Microsoft Teams"),
        ("ONE_DRIVE_", "OneDrive"),
        ("GOOGLECALENDAR_", "Google Calendar"),
        ("GOOGLEDRIVE_", "Google Drive"),
        ("QUICKBOOKS_", "QuickBooks"),
    ];
    for (prefix, name) in NAMES {
        if let Some(action) = slug.strip_prefix(prefix) {
            return ((*name).to_string(), action);
        }
    }
    let (app, action) = slug.split_once('_').unwrap_or((slug, ""));
    (capitalise(&app.to_lowercase()), action)
}

fn capitalise(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

/// Static, curated app catalogue so the Connectors page grid renders even
/// before the user has a token. Mirrors the cloud's `composio_apps` list so
/// the two stay in sync.
pub fn apps() -> Value {
    // (id, name, icon, color)
    let apps: &[(&str, &str, &str, &str)] = &[
        ("gmail", "Gmail", "mail", "#EA4335"),
        ("googlecalendar", "Google Calendar", "calendar", "#4285F4"),
        ("slack", "Slack", "hash", "#4A154B"),
        ("notion", "Notion", "book-open", "#000000"),
        ("googledrive", "Google Drive", "folder", "#0F9D58"),
        ("github", "GitHub", "git-branch", "#24292F"),
        ("jira", "Jira", "layers", "#0052CC"),
        ("trello", "Trello", "layout-grid", "#0079BF"),
        ("todoist", "Todoist", "check-square", "#E44332"),
        ("linear", "Linear", "zap", "#5E6AD2"),
        ("asana", "Asana", "target", "#F06A6A"),
        ("hubspot", "HubSpot", "circle-dot", "#FF7A59"),
        ("outlook", "Outlook", "mail", "#0078D4"),
        ("one_drive", "OneDrive", "folder", "#0078D4"),
        ("excel", "Excel", "table", "#217346"),
        ("microsoft_teams", "Microsoft Teams", "hash", "#6264A7"),
        ("quickbooks", "QuickBooks", "receipt", "#2CA01C"),
        ("xero", "Xero", "receipt", "#13B5EA"),
    ];
    let apps: Vec<Value> = apps
        .iter()
        .map(|(id, name, icon, color)| {
            json!({ "id": id, "name": name, "icon": icon, "color": color })
        })
        .collect();
    json!({ "apps": apps })
}

/// An app zWork can connect, found by how a person or the model names it:
/// "gmail", "Google Calendar", "microsoft teams" and "OneDrive" all match.
/// Returns its slug (what `connect` takes) and its display name. Offline:
/// looks in the curated list, then the bundled catalogue snapshot.
pub fn find_app(raw: &str) -> Option<(String, String)> {
    let key = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    let wanted = key(raw);
    if wanted.is_empty() {
        return None;
    }
    let curated = apps();
    let bundled = bundled_catalog();
    let listed = curated["apps"].as_array().into_iter().flatten().map(|a| (&a["id"], &a["name"]));
    let catalogued = bundled["toolkits"].as_array().into_iter().flatten().map(|t| (&t["slug"], &t["name"]));
    listed.chain(catalogued).find_map(|(slug, name)| {
        let (slug, name) = (slug.as_str()?, name.as_str().unwrap_or_default());
        (key(slug) == wanted || key(name) == wanted)
            .then(|| (slug.to_ascii_lowercase(), if name.is_empty() { capitalise(slug) } else { name.to_string() }))
    })
}

/// Snapshot of Composio's Toolkit Catalog, trimmed to apps a person can
/// connect in one step. Regenerate with `scripts/sync-composio-catalog.py`.
const BUNDLED_CATALOG: &str = include_str!("composio_catalog.json");

/// How long a live catalogue from zWork Cloud is reused before asking again.
const CATALOG_TTL: Duration = Duration::from_secs(6 * 60 * 60);

static CATALOG_CACHE: std::sync::Mutex<Option<(std::time::Instant, Value)>> = std::sync::Mutex::new(None);

fn bundled_catalog() -> Value {
    let mut v: Value = serde_json::from_str(BUNDLED_CATALOG).unwrap_or_else(|_| json!({ "toolkits": [] }));
    v["source"] = json!("bundled");
    v
}

/// Every toolkit has a slug, a name and a logo, whichever side it came from.
fn tidy_catalog(mut v: Value) -> Option<Value> {
    let list = v.get_mut("toolkits")?.as_array_mut()?;
    list.retain(|t| t.get("slug").and_then(|s| s.as_str()).is_some_and(|s| !s.is_empty()));
    for t in list.iter_mut() {
        let slug = t["slug"].as_str().unwrap_or_default().to_lowercase();
        if t.get("logo").and_then(|l| l.as_str()).map_or(true, str::is_empty) {
            t["logo"] = json!(format!("https://logos.composio.dev/api/{slug}"));
        }
        if t.get("name").and_then(|n| n.as_str()).map_or(true, str::is_empty) {
            t["name"] = json!(slug.clone());
        }
        t["slug"] = json!(slug);
    }
    if list.is_empty() {
        return None;
    }
    Some(v)
}

/// `GET /catalog` → `{ toolkits: [{ slug, name, description, logo, categories,
/// auth, tools }], source: "live" | "bundled" }`. The live list comes from
/// Composio's Toolkit Catalog API through zWork Cloud; without a sign-in, or
/// when the cloud doesn't answer, the bundled snapshot keeps the storefront
/// browsable.
pub async fn catalog() -> Value {
    if let Some((at, v)) = CATALOG_CACHE.lock().ok().and_then(|c| c.clone()) {
        if at.elapsed() < CATALOG_TTL {
            return v;
        }
    }
    let live = match authed_client() {
        Some(client) => match client.get(format!("{}/catalog", cloud_base())).send().await {
            Ok(resp) if resp.status().is_success() => resp.json_capped::<Value>(http_body::API).await.ok().and_then(tidy_catalog),
            _ => None,
        },
        None => None,
    };
    match live {
        Some(mut v) => {
            v["source"] = json!("live");
            if let Ok(mut c) = CATALOG_CACHE.lock() {
                *c = Some((std::time::Instant::now(), v.clone()));
            }
            v
        }
        None => tidy_catalog(bundled_catalog()).unwrap_or_else(|| json!({ "toolkits": [], "source": "bundled" })),
    }
}

/// Build the `{connected_apps_block}` substitution for the system prompt from
/// already-fetched tool schemas and the user's connected-app list. Empty when
/// nothing is connected, so the prompt section simply collapses. This mirrors
/// Python's `settings._connected_apps_block`.
pub fn build_connected_apps_block(schemas: &[Value], connected_apps: &[String]) -> String {
    if schemas.is_empty() || connected_apps.is_empty() {
        return String::new();
    }
    let tool_names: Vec<&str> = schemas
        .iter()
        .filter_map(|s| s.get("name").and_then(|n| n.as_str()))
        .collect();
    let app_list = connected_apps
        .iter()
        .map(|a| {
            // Title-case the slug: "googlecalendar" → "Googlecalendar"
            let mut c = a.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let shown: Vec<String> = tool_names
        .iter()
        .take(20)
        .map(|n| format!("`{}`", n))
        .collect();
    let extra = if tool_names.len() > 20 {
        format!("\n  - ...and {} more", tool_names.len() - 20)
    } else {
        String::new()
    };

    // App-specific intent→tool examples. NOTE: real Composio tool names carry
    // a per-install UUID suffix (e.g. `NOTION_SEARCH_PAGES_f0e73709...`), so we
    // deliberately cite tool FAMILIES by `APP_*` wildcard rather than the bare
    // action name. The model must pick the exact name from the schema list
    // above — calling the bare name (`NOTION_SEARCH_PAGES`) yields a 404. This
    // is the regression that broke Notion in 0.5.0-beta.5.
    let lower: Vec<String> = connected_apps.iter().map(|a| a.to_lowercase()).collect();
    let mut examples: Vec<&str> = Vec::new();
    if lower.iter().any(|a| a == "gmail") {
        examples.extend(&[
            "  - \"check my email\" / \"any new emails?\" → `composio__GMAIL_FETCH_EMAILS`; with no arguments it returns the newest ~25 inbox messages (headers + snippet only)",
            "  - to find SPECIFIC emails (a sender, a company, a subject, a date range), ALWAYS pass `query` in Gmail search syntax: `from:elsevier`, `subject:invoice`, `is:unread`, `after:2026/08/01`, `has:attachment`, or plain words like `elsevier proof`. Never scan the newest 25 hoping the email is there.",
            "  - to be THOROUGH (\"did I miss anything important today?\", \"summarize everything from X\"), keep paging: re-call `GMAIL_FETCH_EMAILS` with the same `query` plus the previous call's `nextPageToken` as `page_token` until no `nextPageToken` comes back.",
            "  - to read one full message body, use `composio__GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID` with the messageId from a FETCH_EMAILS result",
            "  - \"send an email to X about Y\" → `composio__GMAIL_SEND_EMAIL` (recipient_email, subject, body); \"reply to that\" → `composio__GMAIL_REPLY_TO_THREAD` (thread_id, recipient_email, message_body); \"draft\" → `composio__GMAIL_CREATE_EMAIL_DRAFT`",
        ]);
    }
    if lower.iter().any(|a| a == "googlecalendar") {
        examples.extend(&[
            "  - \"what's on my calendar\" / \"any meetings today?\" → a `composio__GOOGLECALENDAR_*` events-listing tool",
            "  - \"schedule a meeting\" / \"add to calendar\" → a `composio__GOOGLECALENDAR_*` create tool",
        ]);
    }
    if lower.iter().any(|a| a == "slack") {
        examples.extend(&[
            "  - \"send a Slack message\" / \"message X on Slack\" → a `composio__SLACK_SEND_*` tool",
            "  - \"check Slack\" / \"read channel messages\" → a `composio__SLACK_*` messages-listing tool",
        ]);
    }
    if lower.iter().any(|a| a == "notion") {
        examples.extend(&[
            "  - \"search my Notion\" / \"find in Notion\" → a `composio__NOTION_*SEARCH*` tool",
            "  - \"create a Notion page\" → a `composio__NOTION_*CREATE*` tool (you MUST supply the required params, e.g. title and parent_id)",
        ]);
    }
    if lower.iter().any(|a| a == "github") {
        examples.push(
            "  - \"create an issue\" / \"open a PR\" → use the matching `composio__GITHUB_*` tool",
        );
    }
    if lower
        .iter()
        .any(|a| matches!(a.as_str(), "jira" | "linear" | "trello" | "asana"))
    {
        examples.push("  - \"create a ticket\" / \"check my tasks\" → use the matching `composio__` tool for that app");
    }

    let examples_block = if examples.is_empty() {
        String::new()
    } else {
        format!("\nExamples:\n{}", examples.join("\n"))
    };

    // The catch-all rule: never invent a Composio tool name. Pick from the
    // catalogue above verbatim. This is the single most important rule for
    // Composio reliability — the model hallucinating bare names was the
    // direct cause of the beta.5 404 storm.
    let naming_rule = "\nThese app actions are off until you call `use_app` with the app's name (once per app, \
        only when the task needs that app); after that they appear in your tool list.\n\
        IMPORTANT: call Composio tools by the EXACT name in the tool list \
        (copy it literally, including any suffix). A guessed or shortened name will fail.\n\nCalling rules:\n  \
        - Read/list tools (FETCH_EMAILS, GET_EVENTS, SEARCH_*) work with no arguments and return \
        the newest items. If that first page didn't answer the question, do NOT call it again the \
        same way: add a search `query`, page with `page_token`, or read a specific item by id.\n  \
        - For Gmail specifically: no-argument FETCH_EMAILS returns at most ~25 INBOX messages \
        (headers and a short snippet, no bodies). To look for a particular email, put words from \
        it in `query` (sender, company, subject words, `after:YYYY/MM/DD`). If the response has a \
        `nextPageToken`, more messages match — pass it back as `page_token` with the same query \
        whenever you need to be thorough. Only call `GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID` for a \
        message whose full body you actually need.\n  \
        - Write/create tools (SEND_EMAIL, REPLY_TO_THREAD, CREATE_PAGE, CREATE_EVENT, CREATE_TASK) \
        REQUIRE real arguments. Do not call them with `{}`. Infer each required field from the \
        user's request, and if one genuinely isn't knowable, ASK the user instead of calling with \
        empty input — an empty create call always fails.\n  \
        - Results from list tools are SUMMARY envelopes (id + headers + snippet). Call the \
        matching FETCH_*_BY_ID tool to read a full body only when you actually need it.";

    format!(
        "\n## Connected Apps (Composio)\n\
         The user has connected these apps: {app_list}. Prefer the matching `composio__*` tool \
         when the user asks to do something with one of them. Available Composio tools:\n  - {tools}{extra}{examples_block}{naming_rule}",
        app_list = app_list,
        tools = shown.join("\n  - "),
        extra = extra,
        examples_block = examples_block,
        naming_rule = naming_rule,
    )
}

/// Fetch the connected-app list (active apps only) for prompt building.
pub async fn connected_apps() -> Vec<String> {
    let v = status().await;
    v.get("connected_apps")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.as_str().map(|x| x.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Fetch the connected-app tool catalogue from the cloud so the agent loop
/// can advertise `composio__*` tools to the model. Returns `[]` when the
/// user has no token or no apps are connected.
pub async fn all_tool_schemas() -> Vec<Value> {
    let Some(client) = authed_client() else {
        return Vec::new();
    };
    let resp = match client.get(format!("{}/tools", cloud_base())).send().await {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    // Every connected app's tools in one reply, so it gets the large cap.
    let body: Value = match resp.json_capped(http_body::LARGE).await {
        Ok(v) => v,
        Err(e) => {
            let kind = match e {
                http_body::BodyError::TooLarge(_) => "too large",
                http_body::BodyError::Read(_) => "read failed",
                http_body::BodyError::Json(_) => "not JSON",
            };
            tracing::warn!("composio: tool list unusable ({kind}): {e}");
            return Vec::new();
        }
    };
    let tools = body
        .get("tools")
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();
    repair_tool_schemas(tools).into_iter().map(slim_tool_schema).collect()
}

/// Some actions (Notion's page and row writers) ship 30–76k-char schemas
/// that inline every block type. Drop `title`s, and past a few levels deep
/// keep only the type and a short description; Composio still validates.
/// shortcut: fixed depth 3 for big schemas, upgrade to per-field rules if the model misfills Notion blocks.
fn slim_tool_schema(mut tool: Value) -> Value {
    fn strip(v: &mut Value, depth: usize, cut: bool) {
        match v {
            Value::Object(m) => {
                m.remove("title");
                m.remove("examples");
                if cut && depth >= 3 && (m.contains_key("properties") || m.contains_key("anyOf") || m.contains_key("oneOf") || m.contains_key("items")) {
                    let ty = m.get("type").cloned().unwrap_or(json!("object"));
                    let desc: String = m.get("description").and_then(|d| d.as_str()).unwrap_or("").chars().take(200).collect();
                    m.clear();
                    m.insert("type".into(), ty);
                    if !desc.is_empty() { m.insert("description".into(), json!(desc)); }
                    return;
                }
                for x in m.values_mut() { strip(x, depth + 1, cut); }
            }
            Value::Array(a) => for x in a { strip(x, depth, cut); },
            _ => {}
        }
    }
    let cut = tool.get("parameters").map_or(false, |p| p.to_string().len() > 8_000);
    if let Some(p) = tool.get_mut("parameters") { strip(p, 0, cut); }
    tool
}

#[cfg(test)]
mod slim_tests {
    use super::*;
    #[test]
    fn big_schema_is_cut_small_one_keeps_shape() {
        let deep = json!({"type":"object","title":"X","properties":{"a":{"type":"object","properties":{"b":{"type":"object","properties":{"c":{"type":"string","description":"d".repeat(9000)}}}}}}});
        let out = slim_tool_schema(json!({"name":"n","parameters":deep}));
        assert!(out["parameters"].get("title").is_none());
        assert!(out.to_string().len() < 1000);
        let small = json!({"name":"n","parameters":{"type":"object","properties":{"a":{"type":"object","properties":{"b":{"type":"object","properties":{"c":{"type":"string"}}}}}}}});
        assert!(slim_tool_schema(small)["parameters"]["properties"]["a"]["properties"]["b"]["properties"]["c"].is_object());
    }
}

/// True when a schema advertises no parameters at all.
fn has_empty_parameters(tool: &Value) -> bool {
    let params = tool.get("parameters").or_else(|| tool.get("input_schema"));
    params
        .and_then(|p| p.get("properties"))
        .and_then(|p| p.as_object())
        .map_or(true, |m| m.is_empty())
}

/// Fill in what the cloud catalogue leaves out for the apps people use most.
///
/// The cloud proxy has shipped every Composio tool with an empty parameter
/// list and only the first 20 tools per app (Gmail stopped at `GET_FILTER`:
/// no send, no reply). With no `query` field the model could only ever call
/// `GMAIL_FETCH_EMAILS` with `{}`, got the same 25 newest messages back, and
/// tripped the repeated-action guard. So: a tool that arrives without
/// parameters gets the known schema, and when Gmail is connected the core
/// Gmail tools are added if missing. The execute endpoint accepts any slug,
/// so the added tools work even when the catalogue never listed them.
pub fn repair_tool_schemas(mut tools: Vec<Value>) -> Vec<Value> {
    for tool in tools.iter_mut() {
        if !has_empty_parameters(tool) {
            continue;
        }
        let name = tool.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let slug = name.strip_prefix(TOOL_PREFIX).unwrap_or(name);
        if let Some(known) = known_tool(slug) {
            tool["parameters"] = known["parameters"].clone();
            let desc = tool.get("description").and_then(|d| d.as_str()).unwrap_or("");
            if desc.trim().is_empty() || desc.starts_with("Composio action:") {
                tool["description"] = known["description"].clone();
            }
        }
    }
    let has_gmail = tools.iter().any(|t| {
        t.get("name")
            .and_then(|n| n.as_str())
            .map_or(false, |n| n.starts_with("composio__GMAIL_"))
    });
    if has_gmail {
        for slug in GMAIL_CORE_TOOLS {
            let name = format!("{TOOL_PREFIX}{slug}");
            if !tools.iter().any(|t| t.get("name").and_then(|n| n.as_str()) == Some(name.as_str())) {
                if let Some(known) = known_tool(slug) {
                    tools.push(known);
                }
            }
        }
    }
    tools
}

/// Gmail tools every connected inbox should have, read and write.
const GMAIL_CORE_TOOLS: &[&str] = &[
    "GMAIL_FETCH_EMAILS",
    "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID",
    "GMAIL_FETCH_MESSAGE_BY_THREAD_ID",
    "GMAIL_LIST_THREADS",
    "GMAIL_SEND_EMAIL",
    "GMAIL_REPLY_TO_THREAD",
    "GMAIL_CREATE_EMAIL_DRAFT",
];

/// Input schemas for the core Gmail tools, copied from Composio's own
/// definitions (version 20261105) with long descriptions shortened.
fn known_tool(slug: &str) -> Option<Value> {
    let str_list = |desc: &str| json!({ "type": "array", "items": { "type": "string" }, "description": desc });
    let (description, properties, required): (&str, Value, Vec<&str>) = match slug {
        "GMAIL_FETCH_EMAILS" => (
            "List or search Gmail messages. Pass `query` in Gmail search syntax to find specific mail; returns ids, headers and snippets, plus `nextPageToken` when more exist.",
            json!({
                "query": { "type": "string", "description": "Gmail search query, e.g. `from:alice@example.com is:unread`, `subject:invoice after:2026/01/01`, `has:attachment`. Use is: for unread/starred/important, label: only for user-made labels. Omit for the newest inbox mail." },
                "label_ids": str_list("Only messages that carry all of these label ids, e.g. [\"INBOX\"], [\"UNREAD\"], [\"SENT\"]."),
                "max_results": { "type": "integer", "description": "Messages per page (default 25, at most 100)." },
                "page_token": { "type": "string", "description": "The `nextPageToken` from the previous call, to get the next page of the same search." },
                "include_payload": { "type": "boolean", "description": "Include full bodies. Leave false and read single messages by id instead." },
                "include_spam_trash": { "type": "boolean", "description": "Also search Spam and Trash." }
            }),
            vec![],
        ),
        "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID" => (
            "Read one Gmail message in full, by the message id from a list or search result.",
            json!({
                "message_id": { "type": "string", "description": "Gmail message id (hex string such as 19b11732c1b5e8f0)." },
                "format": { "type": "string", "enum": ["full", "metadata", "minimal", "raw"], "description": "`full` (default) includes the body." }
            }),
            vec!["message_id"],
        ),
        "GMAIL_FETCH_MESSAGE_BY_THREAD_ID" => (
            "Read every message in one Gmail conversation, by thread id.",
            json!({
                "thread_id": { "type": "string", "description": "Gmail thread id (hex string)." },
                "page_token": { "type": "string", "description": "Next page of a long thread." }
            }),
            vec!["thread_id"],
        ),
        "GMAIL_LIST_THREADS" => (
            "List or search Gmail conversations (threads).",
            json!({
                "query": { "type": "string", "description": "Gmail search query, same syntax as in the Gmail search box." },
                "max_results": { "type": "integer", "description": "Threads to return (default 10)." },
                "page_token": { "type": "string", "description": "Next page token from the previous call." },
                "verbose": { "type": "boolean", "description": "Include message details for each thread." }
            }),
            vec![],
        ),
        "GMAIL_SEND_EMAIL" => (
            "Send a new email from the connected Gmail account.",
            json!({
                "recipient_email": { "type": "string", "description": "Main recipient's email address." },
                "subject": { "type": "string", "description": "Subject line." },
                "body": { "type": "string", "description": "Message text (plain text, or HTML with is_html true)." },
                "cc": str_list("Cc addresses."),
                "bcc": str_list("Bcc addresses."),
                "extra_recipients": str_list("More To addresses."),
                "is_html": { "type": "boolean", "description": "True when body is HTML." }
            }),
            vec!["recipient_email", "body"],
        ),
        "GMAIL_REPLY_TO_THREAD" => (
            "Reply inside an existing Gmail conversation.",
            json!({
                "thread_id": { "type": "string", "description": "Thread id of the conversation being answered." },
                "message_body": { "type": "string", "description": "Reply text (plain text, or HTML with is_html true)." },
                "recipient_email": { "type": "string", "description": "Who the reply goes to." },
                "cc": str_list("Cc addresses."),
                "bcc": str_list("Bcc addresses."),
                "extra_recipients": str_list("More To addresses."),
                "is_html": { "type": "boolean", "description": "True when message_body is HTML." }
            }),
            vec!["thread_id", "message_body", "recipient_email"],
        ),
        "GMAIL_CREATE_EMAIL_DRAFT" => (
            "Save an email as a Gmail draft without sending it.",
            json!({
                "recipient_email": { "type": "string", "description": "Main recipient's email address." },
                "subject": { "type": "string", "description": "Subject line." },
                "body": { "type": "string", "description": "Message text (plain text, or HTML with is_html true)." },
                "cc": str_list("Cc addresses."),
                "bcc": str_list("Bcc addresses."),
                "extra_recipients": str_list("More To addresses."),
                "thread_id": { "type": "string", "description": "Thread id when the draft is a reply; omit for a new conversation." },
                "is_html": { "type": "boolean", "description": "True when body is HTML." }
            }),
            vec![],
        ),
        _ => return None,
    };
    Some(json!({
        "name": format!("{TOOL_PREFIX}{slug}"),
        "description": description,
        "parameters": { "type": "object", "properties": properties, "required": required },
    }))
}

/// Soft cap on a single shaped Composio result. List payloads are summarized
/// to lightweight envelopes first (see `shape_email_list` / `shape_json`);
/// anything still above this after shaping is truncated with a note, so a
/// runaway list endpoint can never re-feed a 100 KB+ blob to the model in one
/// turn. The threshold is generous on purpose: most well-shaped responses fit
/// comfortably and we only ever trim the long tail.
const SHAPED_RESULT_CAP: usize = 8_000;

/// Default page size for a Gmail list/search when the model didn't supply one
/// (or supplied an absurd one). With `include_payload: false` (enforced below)
/// each message is ~0.5–2 KB of headers + snippet, so 25/page is cheap and
/// gives good coverage. The model PAGINATES via `page_token` (surfaced from
/// the response's `nextPageToken` by `shape_email_list`) when it needs to be
/// thorough — see the prompt rule in `connected_apps_block`.
const GMAIL_DEFAULT_MAX_RESULTS: i64 = 25;
/// Hard ceiling we'll forward even if the model asked for more. Composio's own
/// cap is 500/page; anything above ~100 risks a slow upstream transfer on a
/// heavy mailbox. The model can always page for more instead.
const GMAIL_MAX_MAX_RESULTS: i64 = 100;

/// Inject Gmail-safe defaults into the model's arguments BEFORE forwarding
/// them to the cloud proxy. Composio's `GMAIL_FETCH_EMAILS` returns full HTML
/// bodies + attachment metadata per message (90–170 KB routinely) when called
/// with empty `{}` — for a user with thousands of emails that overflows the
/// 30s request budget and re-triggers the duplicate-`{}` doom loop.
///
/// Only list/search tools are bounded here. Write tools (`SEND_*`) are passed
/// through unchanged, and explicit model-supplied values are preserved when
/// they are smaller than our cap (the model may ask for fewer).
fn apply_gmail_defaults(slug: &str, params: Value) -> Value {
    let upper = slug.to_uppercase();
    let is_gmail_list = upper.contains("GMAIL_FETCH_EMAILS") || upper.contains("GMAIL_SEARCH");
    if !is_gmail_list {
        return params;
    }

    // Coerce to an object. The model usually sends `{}`; if it sent a non-
    // object by mistake, start from a clean object rather than failing.
    let mut obj = match params {
        Value::Object(m) => m,
        other => {
            if other == Value::Null {
                serde_json::Map::new()
            } else {
                // Unexpected but non-null: leave untouched rather than discard
                // the model's intent.
                return other;
            }
        }
    };

    // Bound `max_results`: default 25 if absent, clamp to 100 if the model
    // asked for an absurd page. With `include_payload: false` (below) each
    // message is small, so we don't need to be stingy — but unbounded pages
    // on a heavy mailbox are exactly what caused the original doom loop.
    let capped = match obj.get("max_results").and_then(|v| v.as_i64()) {
        Some(n) => n.clamp(1, GMAIL_MAX_MAX_RESULTS),
        None => GMAIL_DEFAULT_MAX_RESULTS,
    };
    obj.insert("max_results".to_string(), json!(capped));

    // Metadata-only by default. Full payloads (`include_payload: true`) are
    // the dominant size contributor and the model rarely needs them from a
    // list call — it follows up with `FETCH_MESSAGE_BY_MESSAGE_ID` for any
    // body it actually wants. Preserve an explicit model choice.
    if !obj.contains_key("include_payload") {
        obj.insert("include_payload".to_string(), json!(false));
    }

    // Scope an unqualified fetch to INBOX so "check my email" doesn't pull
    // from All Mail / Sent / Drafts etc. Skip if the model already narrowed
    // via `query`/`label_ids`, OR is paginating (`page_token` continues the
    // previous search — injecting `label_ids` there would restart from page 1
    // instead of advancing).
    let has_page = obj.contains_key("page_token");
    let has_query = obj
        .get("query")
        .map(|v| v.as_str().map_or(true, |s| !s.trim().is_empty()))
        .unwrap_or(false);
    let has_labels = obj
        .get("label_ids")
        .and_then(|v| v.as_array())
        .map_or(false, |a| !a.is_empty());
    if !has_page && !has_query && !has_labels {
        obj.insert("label_ids".to_string(), json!(["INBOX"]));
    }

    Value::Object(obj)
}

/// Execute a `composio__<slug>` tool against the cloud proxy. The result is
/// shaped like a tool result (`{ "isError": bool, "content": [...] }`) so the
/// agent loop can forward it directly.
///
/// Two things happen here that the raw cloud response does NOT do:
///   1. Bulky list endpoints are summarized into lightweight envelopes before
///      they re-enter the agent context — Gmail's `FETCH_EMAILS` returns full
///      HTML bodies + attachment metadata per message (90–170 KB routinely),
///      which drowned the model and triggered the duplicate-`{}` doom loop.
///      We keep the IDs and headers and drop the body, leaving the model free
///      to call `FETCH_MESSAGE_BY_MESSAGE_ID` for any message it actually
///      needs the body of.
///   2. Composio frequently reports failures inside a 200-OK body
///      (`{ "successful": false, "error": ... }` or `data.status_code >= 400`).
///      Those were being returned `isError:false`, so the model saw "success"
///      with an error string and re-tried with the same `input={}`. We lift
///      those to real `isError:true` so the model treats them as failures.
pub async fn call_tool(prefixed_name: &str, params: Value) -> Value {
    if !prefixed_name.starts_with(TOOL_PREFIX) {
        return json!({
            "isError": true,
            "content": [{ "type": "text", "text": format!("not a Composio tool: {}", prefixed_name) }]
        });
    }
    let slug = &prefixed_name[TOOL_PREFIX.len()..];
    let Some(client) = authed_client() else {
        return json!({
            "isError": true,
            "content": [{ "type": "text", "text":
                "Composio is not configured. Sign in to zWork Cloud and connect an app." }]
        });
    };
    let endpoint = format!("{}/tools/execute/{}", cloud_base(), slug);

    // Bound Gmail list/search args before forwarding (see apply_gmail_defaults).
    let params = apply_gmail_defaults(slug, params);

    let raw = match client.post(&endpoint).json(&params).send().await {
        Ok(resp) if resp.status().is_success() => match resp.json_capped::<Value>(http_body::LARGE).await {
            Ok(v) => v,
            Err(_) => {
                return json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": "Composio returned an invalid response" }]
                })
            }
        },
        Ok(resp) => {
            let status = resp.status();
            let body = resp.error_text().await;
            return json!({
                "isError": true,
                "content": [{ "type": "text", "text":
                    format!("Composio {}: {} {}", slug, status.as_u16(),
                            body.chars().take(300).collect::<String>()) }]
            });
        }
        Err(e) => {
            return json!({
                "isError": true,
                "content": [{ "type": "text", "text": format!("Composio {}: {}", slug, e) }]
            })
        }
    };
    let raw = unwrap_proxy_reply(raw);

    // The cloud wraps every action result in `{ data: {...}, successful: bool,
    // error: ... }`. A 200 with `successful:false` (or `data.status_code` in
    // 4xx/5xx) is a body-level failure — surface it as a real error instead
    // of masquerading as success.
    let (raw_str, success_flag, err_str) = extract_cloud_envelope(&raw, slug);
    if !success_flag {
        return json!({
            "isError": true,
            "content": [{ "type": "text", "text":
                format!("Composio {} failed: {}", slug,
                        err_str.chars().take(400).collect::<String>()) }]
        });
    }

    // Shape bulky payloads into lightweight envelopes, then cap anything still
    // oversized. `raw` is consumed and rebuilt as the user-facing payload.
    let shaped = shape_result(slug, &raw, &raw_str);
    let capped = cap_result(&shaped);

    let is_error = capped.is_error;
    let text = capped.text;
    json!({
        "isError": is_error,
        "content": [{ "type": "text", "text": text }]
    })
}

/// Run an app action and hand back its raw `data`, unshaped, for code that
/// reads the result itself (the Today page's calendar) rather than a model.
pub async fn execute_raw(slug: &str, params: Value) -> Result<Value, String> {
    let client = authed_client().ok_or_else(|| "Not signed in to zWork Cloud".to_string())?;
    let endpoint = format!("{}/tools/execute/{}", cloud_base(), slug);
    let resp = client.post(&endpoint).json(&params).send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{slug}: {}", status.as_u16()));
    }
    let raw = unwrap_proxy_reply(resp.json_capped::<Value>(http_body::LARGE).await.map_err(|e| e.to_string())?);
    if raw.get("isError").and_then(|v| v.as_bool()) == Some(true)
        || raw.get("successful").and_then(|v| v.as_bool()) == Some(false)
    {
        let err = raw.get("error").and_then(|e| e.as_str()).unwrap_or("the action failed");
        return Err(format!("{slug}: {}", err.chars().take(200).collect::<String>()));
    }
    Ok(raw.get("data").cloned().unwrap_or(raw))
}

/// The cloud proxy returns Composio's reply as a JSON string inside
/// `{ isError: false, content: [{ text }] }`; parse it back out so the
/// failure check and result shaping below see `successful` / `data`.
fn unwrap_proxy_reply(raw: Value) -> Value {
    if raw.get("isError").and_then(|v| v.as_bool()) == Some(false) {
        let inner = raw.pointer("/content/0/text").and_then(|t| t.as_str())
            .and_then(|t| serde_json::from_str::<Value>(t).ok())
            .filter(|v| v.get("successful").is_some() || v.get("data").is_some());
        if let Some(inner) = inner {
            return inner;
        }
    }
    raw
}

/// Pull the `(payload_json_string, success, error_message)` triple out of a
/// raw Composio cloud response. The envelope is either
/// `{ "data": {...}, "successful": bool, "error": "..." }` (action success)
/// or `{ "isError": true, "content": [...] }` (already an error from our
/// transport layer — pass it through).
fn extract_cloud_envelope(raw: &Value, slug: &str) -> (String, bool, String) {
    // Already-shaped error from our transport layer.
    if raw.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        let text = raw
            .get("content")
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
            .and_then(|b| b.get("text"))
            .and_then(|t| t.as_str())
            .unwrap_or("Composio error")
            .to_string();
        return (text.clone(), false, text);
    }

    let successful = raw
        .get("successful")
        .and_then(|v| v.as_bool())
        .unwrap_or(true); // legacy payloads without the flag are treated as success
    let error_str = raw
        .get("error")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    // data.status_code >= 400 is also a body-level failure even if the cloud
    // forgot to set successful:false.
    let data_status = raw
        .get("data")
        .and_then(|d| d.get("status_code"))
        .and_then(|v| v.as_u64())
        .unwrap_or(200);
    let success = successful && data_status < 400;

    let payload_str = if let Some(data) = raw.get("data") {
        // Many Composio actions put the real payload under `data.data`; others
        // under `data.messages` / `data.items`. Stringify whatever's there.
        data.to_string()
    } else {
        raw.to_string()
    };
    let _ = slug;
    (payload_str, success, error_str)
}

/// One shaped result with metadata the agent loop needs.
struct Shaped {
    text: String,
    is_error: bool,
}

/// Cap a shaped result string to [`SHAPED_RESULT_CAP`] bytes. Long JSON
/// string fields are trimmed in place first (keeps the structure readable),
/// then anything still over is hard-cut. Nothing is lost: the full result is
/// saved to a file and the note tells the model to page through it.
fn cap_result(shaped: &Shaped) -> Shaped {
    if shaped.text.len() <= SHAPED_RESULT_CAP {
        return Shaped {
            text: shaped.text.clone(),
            is_error: shaped.is_error,
        };
    }
    let parsed = serde_json::from_str::<Value>(&shaped.text).ok();
    let saved = crate::harness::tools::truncate::spill(&shaped.text, if parsed.is_some() { "json" } else { "txt" });
    let mut text = match parsed {
        Some(mut v) => {
            trim_long_strings(&mut v, SHAPED_RESULT_CAP);
            serde_json::to_string(&v).unwrap_or_else(|_| shaped.text.clone())
        }
        None => shaped.text.clone(),
    };
    if text.len() > SHAPED_RESULT_CAP {
        // String::truncate panics off a char boundary (emoji, CJK in emails).
        let mut cut = SHAPED_RESULT_CAP;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push('…');
    }
    text.push_str(&match saved {
        Some(path) => format!(
            "\n\n[Trimmed to fit. Full result saved to {} — use `read` with offset/limit to see the rest.]",
            path.display()
        ),
        None => "\n\n[Trimmed to fit — the original was larger; refine the query or paginate if you need more.]".into(),
    });
    Shaped {
        text,
        is_error: shaped.is_error,
    }
}

/// Recursively shorten any string value longer than `cap`, in place.
fn trim_long_strings(v: &mut Value, cap: usize) {
    match v {
        Value::String(s) => {
            if s.len() > cap / 2 {
                let keep = cap / 2;
                let head: String = s.chars().take(keep).collect();
                let tail_len = s.chars().count().saturating_sub(keep);
                *s = format!("{head}…[+{tail_len} chars omitted]");
            }
        }
        Value::Array(a) => {
            for item in a.iter_mut() {
                trim_long_strings(item, cap);
            }
        }
        Value::Object(o) => {
            for (_, val) in o.iter_mut() {
                trim_long_strings(val, cap);
            }
        }
        _ => {}
    }
}

/// Per-tool shaping. Returns a `Shaped` with the model-facing string. Falls
/// through to `shape_json` for any tool without a custom shaper — that one
/// drops known-bulky keys (`messageText`, `body`, `html`, `attachmentList`,
/// `attachments`, `raw`) and JSON-serializes the remainder.
fn shape_result(slug: &str, raw: &Value, raw_str: &str) -> Shaped {
    let upper = slug.to_uppercase();
    if upper.contains("GMAIL_FETCH_EMAILS") || upper.contains("GMAIL_SEARCH") {
        return shape_email_list(raw);
    }
    if upper.starts_with("GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID")
        || upper.starts_with("GMAIL_FETCH_MAIL")
        || upper.starts_with("GMAIL_GET_MESSAGE")
    {
        return shape_single_message(raw);
    }
    shape_json(raw, raw_str)
}

/// Gmail list/search → array of `{ messageId, from, to, subject, date,
/// labelIds, snippet }`. The `messageText` (full HTML body, routinely 5–50 KB
/// each) and `attachmentList` are dropped — the model can call
/// `GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID` with the kept `messageId` for any body
/// it actually needs. Snippets are pre-truncated so a folder of long emails
/// can't blow the cap on its own.
fn shape_email_list(raw: &Value) -> Shaped {
    let messages = raw
        .get("data")
        .and_then(|d| d.get("messages"))
        .and_then(|m| m.as_array());

    let Some(messages) = messages else {
        // Unexpected shape — fall back to generic JSON shaping so we still
        // return *something* useful rather than an empty envelope.
        return shape_json(raw, &raw.to_string());
    };

    let envelopes: Vec<Value> = messages
        .iter()
        // Safety net: `apply_gmail_defaults` already caps the page size at
        // GMAIL_MAX_MAX_RESULTS (100), so this take rarely fires — it's here
        // so a malformed/oversized upstream response can't blow the context.
        .take(120)
        .map(|m| {
            let snippet = m
                .get("messageText")
                .and_then(|t| t.as_str())
                .map(|s| {
                    // Strip HTML tags + collapse whitespace for a plain-text
                    // snippet. Cheaper than a real parser and good enough for
                    // a 200-char preview.
                    let plain = strip_html(s);
                    let plain = collapse_ws(&plain);
                    plain.chars().take(280).collect::<String>()
                })
                .unwrap_or_default();
            json!({
                "messageId": m.get("messageId").cloned().unwrap_or(Value::Null),
                "from": m.get("sender").or_else(|| m.get("from")).cloned().unwrap_or(Value::Null),
                "to": m.get("to").cloned().unwrap_or(Value::Null),
                "subject": m.get("subject").cloned().unwrap_or(Value::Null),
                "date": m.get("messageTimestamp").or_else(|| m.get("date")).cloned().unwrap_or(Value::Null),
                "labelIds": m.get("labelIds").cloned().unwrap_or(Value::Null),
                "snippet": snippet,
            })
        })
        .collect();

    let total = envelopes.len();

    // Surface Composio's pagination token so the model can keep paging when
    // there are more matches — this is how "did I miss anything?" gets answered
    // thoroughly on a busy inbox instead of the model being stuck on page 1.
    // The token is nested under a few possible shapes depending on Composio's
    // response version, so probe defensively.
    let next_page_token = raw
        .get("data")
        .and_then(|d| {
            d.get("nextPageToken")
                .or_else(|| d.get("next_page_token"))
                .or_else(|| d.get("page_token"))
        })
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let mut note = String::new();
    if total > 0 {
        note.push_str("\n\nNote: bodies were stripped to save context. Call \
            `composio__GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID` with a `messageId` above to read \
            the full message body.");
    }
    if let Some(tok) = &next_page_token {
        // More results exist. Tell the model exactly how to get them.
        note.push_str(&format!(
            "\n\nMORE RESULTS EXIST. To see the next page, call \
             `composio__GMAIL_FETCH_EMAILS` again with the SAME query/label_ids \
             plus `page_token`: \"{}\". Keep paging until there is no \
             nextPageToken if you need to be thorough (e.g. 'did I miss \
             anything important today?').",
            tok
        ));
    }

    Shaped {
        text: format!(
            "{{\"messages\":{},\"count\":{}{}}}",
            serde_json::to_string(&envelopes).unwrap_or_else(|_| "[]".into()),
            total,
            next_page_token
                .as_deref()
                .map(|t| format!(",\"nextPageToken\":{}", serde_json::Value::String(t.to_string())))
                .unwrap_or_default()
        ) + &note,
        is_error: false,
    }
}

/// Single-message fetches keep the body (that's the whole point of asking for
/// one message by ID) but still strip HTML to plain text and drop the
/// attachment metadata — a single Gmail HTML email easily runs 30 KB.
fn shape_single_message(raw: &Value) -> Shaped {
    let Some(data) = raw.get("data") else {
        return shape_json(raw, &raw.to_string());
    };
    // The single-message endpoint returns the message fields at `data.*` or
    // nested under `data.data` depending on the Composio version; handle both.
    let msg = if data.get("messageId").is_some() || data.get("messageText").is_some() {
        data.clone()
    } else if let Some(inner) = data.get("data") {
        inner.clone()
    } else {
        data.clone()
    };

    let body = msg
        .get("messageText")
        .and_then(|t| t.as_str())
        .map(|s| {
            let plain = strip_html(s);
            collapse_ws(&plain).chars().take(4_000).collect::<String>()
        })
        .unwrap_or_default();

    let envelope = json!({
        "messageId": msg.get("messageId").cloned().unwrap_or(Value::Null),
        "from": msg.get("sender").or_else(|| msg.get("from")).cloned().unwrap_or(Value::Null),
        "to": msg.get("to").cloned().unwrap_or(Value::Null),
        "subject": msg.get("subject").cloned().unwrap_or(Value::Null),
        "date": msg.get("messageTimestamp").or_else(|| msg.get("date")).cloned().unwrap_or(Value::Null),
        "labelIds": msg.get("labelIds").cloned().unwrap_or(Value::Null),
        "body": body,
    });
    Shaped {
        text: serde_json::to_string(&envelope).unwrap_or_else(|_| "{}".into()),
        is_error: false,
    }
}

/// Generic JSON shaper for any Composio tool without a custom handler. Drops
/// the well-known bulky keys (full bodies / raw payloads / attachment blobs)
/// and serializes what's left. If the result is still large it'll be capped by
/// [`cap_result`] downstream.
fn shape_json(raw: &Value, raw_str: &str) -> Shaped {
    let mut v = raw.clone();
    let bulky_keys = [
        "messageText",
        "body",
        "html",
        "htmlBody",
        "raw",
        "attachmentList",
        "attachments",
        "content_raw",
    ];
    strip_keys(&mut v, &bulky_keys);
    Shaped {
        text: serde_json::to_string(&v).unwrap_or_else(|_| raw_str.to_string()),
        is_error: false,
    }
}

/// Recursively delete any object key in `keys` from a JSON tree, in place.
fn strip_keys(v: &mut Value, keys: &[&str]) {
    match v {
        Value::Object(o) => {
            let to_remove: Vec<String> = o
                .keys()
                .filter(|k| keys.contains(&k.as_str()))
                .cloned()
                .collect();
            for k in to_remove {
                o.remove(&k);
            }
            for (_, child) in o.iter_mut() {
                strip_keys(child, keys);
            }
        }
        Value::Array(a) => {
            for item in a.iter_mut() {
                strip_keys(item, keys);
            }
        }
        _ => {}
    }
}

/// Cheap HTML → plain-text: drop tags, decode the few entities that show up in
/// email preheaders. Not a full parser, but bodies are HTML-stripped again at
/// display time anyway — this is only for the snippet we put in context.
fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out = out.replace("&nbsp;", " ");
    out = out.replace("&amp;", "&");
    out = out.replace("&lt;", "<");
    out = out.replace("&gt;", ">");
    out = out.replace("&quot;", "\"");
    out = out.replace("&#39;", "'");
    out
}

/// Collapse runs of whitespace into single spaces — HTML-stripped email text
/// is full of leftover newlines and indentation that bloats the snippet.
fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_has_the_office_apps_with_logos() {
        let v = tidy_catalog(bundled_catalog()).expect("bundled catalog parses");
        let list = v["toolkits"].as_array().unwrap();
        assert!(list.len() > 50);
        for slug in ["gmail", "outlook", "quickbooks", "xero", "slack"] {
            let t = list.iter().find(|t| t["slug"] == slug).unwrap_or_else(|| panic!("{slug} missing"));
            assert!(t["logo"].as_str().unwrap().starts_with("https://"));
            assert!(!t["categories"].as_array().unwrap().is_empty());
        }
        assert_eq!(v["source"], "bundled");
    }

    #[test]
    fn empty_gmail_schemas_get_real_parameters_and_core_tools() {
        let cloud = vec![
            json!({ "name": "composio__GMAIL_FETCH_EMAILS", "description": "Composio action: Fetch emails",
                    "parameters": { "type": "object", "properties": {} } }),
            json!({ "name": "composio__GMAIL_GET_FILTER", "description": "Get a filter",
                    "parameters": { "type": "object", "properties": {} } }),
        ];
        let tools = repair_tool_schemas(cloud);
        let fetch = tools.iter().find(|t| t["name"] == "composio__GMAIL_FETCH_EMAILS").unwrap();
        assert!(fetch["parameters"]["properties"]["query"].is_object());
        assert!(!fetch["description"].as_str().unwrap().starts_with("Composio action:"));
        // Unknown tool stays as the cloud sent it.
        let filter = tools.iter().find(|t| t["name"] == "composio__GMAIL_GET_FILTER").unwrap();
        assert_eq!(filter["description"], "Get a filter");
        // Send / reply / draft were missing from the catalogue and are added.
        for slug in ["GMAIL_SEND_EMAIL", "GMAIL_REPLY_TO_THREAD", "GMAIL_CREATE_EMAIL_DRAFT"] {
            let name = format!("composio__{slug}");
            let t = tools.iter().find(|t| t["name"] == name.as_str()).unwrap_or_else(|| panic!("{slug} missing"));
            assert!(!t["parameters"]["properties"].as_object().unwrap().is_empty());
        }
        assert_eq!(tools.iter().filter(|t| t["name"] == "composio__GMAIL_FETCH_EMAILS").count(), 1);
    }

    #[test]
    fn complete_schemas_and_other_apps_are_left_alone() {
        let real = json!({ "type": "object", "properties": { "query": { "type": "string" }, "verbose": { "type": "boolean" } } });
        let cloud = vec![
            json!({ "name": "composio__GMAIL_FETCH_EMAILS", "description": "d", "parameters": real.clone() }),
            json!({ "name": "composio__SLACK_SEND_MESSAGE", "description": "s", "parameters": { "type": "object", "properties": {} } }),
        ];
        let tools = repair_tool_schemas(cloud);
        assert_eq!(tools[0]["parameters"], real);
        assert_eq!(tools[1]["parameters"]["properties"], json!({}));
        let only_slack = repair_tool_schemas(vec![json!({ "name": "composio__SLACK_SEND_MESSAGE", "parameters": {} })]);
        assert_eq!(only_slack.len(), 1, "Gmail tools are only added when Gmail is connected");
    }

    /// Build a synthetic but realistic Gmail FETCH_EMAILS payload matching the
    /// shape that caused the beta.5 doom loop: full HTML body + attachment
    /// metadata per message, multiple messages, ~30 KB+ each.
    fn gmail_list_payload(n: usize) -> Value {
        let big_html = format!(
            "<html><body><div>{}</div></body></html>",
            "Nextdoor alert: driver chases cyclist. ".repeat(400)
        );
        let messages: Vec<Value> = (0..n)
            .map(|i| {
                json!({
                    "messageId": format!("19f2fd73e55356{:02x}", i),
                    "sender": format!("alerts+{}@example.com", i),
                    "to": "user@example.com",
                    "subject": format!("Message {}", i),
                    "messageTimestamp": "2026-07-04T18:00:00Z",
                    "labelIds": ["INBOX", "UNREAD"],
                    "messageText": big_html,
                    "attachmentList": [
                        {"filename": "doc.pdf", "size": 123456, "attachmentId": "ANGjdJ8" },
                        {"filename": "image.png", "size": 98765, "attachmentId": "ANGjdK9" },
                    ],
                })
            })
            .collect();
        json!({ "data": { "messages": messages }, "successful": true })
    }

    #[test]
    fn email_list_is_summarized_to_envelopes() {
        let raw = gmail_list_payload(3);
        let shaped = shape_email_list(&raw);
        assert!(!shaped.is_error);

        // The envelopes must carry the IDs/headers but NOT the body or the
        // attachment metadata — those are what blew up the context.
        assert!(
            shaped.text.contains("19f2fd73e5535600"),
            "expected messageId in shaped output"
        );
        assert!(
            shaped.text.contains("alerts+1@example.com"),
            "expected sender envelope"
        );
        assert!(shaped.text.contains("2026-07-04T18:00:00Z"), "expected messageTimestamp as date");
        assert!(
            !shaped.text.contains("doc.pdf"),
            "attachment metadata must be stripped"
        );
        // The snippet is a plain-text preview of the body — that's the point
        // of keeping it. The full raw HTML markup must NOT appear, only its
        // bounded plain-text snippet.
        assert!(
            shaped.text.contains("snippet"),
            "envelope must carry a snippet field"
        );
        assert!(
            !shaped.text.contains("<html>"),
            "raw HTML markup must not leak into the envelope"
        );
    }

    #[test]
    fn email_list_envelope_is_small_vs_raw() {
        // 10 messages each with a ~16 KB HTML body ≈ 160 KB raw, the regime
        // that killed chat 9579e693 in beta.5. The shaped envelope must be a
        // small fraction of that.
        let raw = gmail_list_payload(10);
        let raw_size = raw.to_string().len();
        let shaped = shape_email_list(&raw);
        let shaped_size = shaped.text.len();
        assert!(
            raw_size > 100_000,
            "test fixture should produce a >100KB payload (was {raw_size})"
        );
        assert!(
            shaped_size < raw_size / 10,
            "shaped ({shaped_size}) should be <10% of raw ({raw_size})"
        );
    }

    #[test]
    fn single_message_keeps_stripped_body() {
        // FETCH_MESSAGE_BY_MESSAGE_ID is the tool the model calls to read one
        // body — so the body must survive (HTML-stripped + capped), unlike the
        // list endpoint which drops it entirely.
        let raw = json!({
            "data": {
                "messageId": "abc123",
                "from": "boss@work.com",
                "subject": "Re: that thing",
                "date": "Thu, 4 Jul 2026 19:00:00 +0000",
                "messageText": "<html><body><p>Please review the <b>Q3</b> report.</p></body></html>",
            },
            "successful": true,
        });
        let shaped = shape_single_message(&raw);
        assert!(shaped.text.contains("abc123"));
        assert!(
            shaped.text.contains("Please review the Q3 report."),
            "stripped body text must be preserved"
        );
        assert!(
            !shaped.text.contains("<html>"),
            "HTML tags must be stripped"
        );
    }

    /// Run `f` with ZWORK_HOME on a fresh folder, so spilled results land
    /// somewhere this test owns. Holds HOME_ENV_LOCK and cleans up after itself.
    fn with_temp_home<T>(f: impl FnOnce() -> T) -> T {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-composio-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);
        let out = f();
        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
        out
    }

    #[test]
    fn cap_truncates_oversized_result() {
        // Force a result over the cap and confirm it gets cut down with a note
        // the model can act on. The soft-trim path replaces long string fields
        // with `…[+N chars omitted]`; the hard-cut fallback appends
        // `…[truncated…]`. Either marker is acceptable as long as it's present.
        let huge = json!({ "data": { "blob": "x".repeat(SHAPED_RESULT_CAP * 2) } });
        let shaped = shape_json(&huge, &huge.to_string());
        let capped = with_temp_home(|| cap_result(&shaped));
        assert!(
            capped.text.len() <= SHAPED_RESULT_CAP + 400,
            "capped text ({}) must be near the cap ({})",
            capped.text.len(),
            SHAPED_RESULT_CAP
        );
        assert!(
            capped.text.contains("chars omitted") && capped.text.contains("Full result saved to"),
            "expected a truncation/omission marker the model can act on; got: {}",
            &capped.text[..capped.text.len().min(200)]
        );
    }

    #[test]
    fn cap_hard_cuts_multibyte_text_and_saves_the_rest() {
        // Plain text (not JSON) full of 3-byte chars: the cut must land on a
        // char boundary, and the full text must be readable from the file.
        let body = "日本語のメール本文。".repeat(SHAPED_RESULT_CAP / 10);
        with_temp_home(|| {
            let capped = cap_result(&Shaped { text: body.clone(), is_error: false });
            assert!(capped.text.len() <= SHAPED_RESULT_CAP + 400);
            let path = capped.text.split("saved to ").nth(1).and_then(|r| r.split(" — ").next()).expect("path in note");
            assert_eq!(std::fs::read_to_string(path).unwrap(), body);
        });
    }

    #[test]
    fn proxy_reply_is_unwrapped_before_the_failure_check() {
        // Verbatim shape from a real trace: the 400 was reported as ok.
        let inner = json!({ "data": { "message": "Following fields are missing: {'message_id'}", "status_code": 400 },
                            "successful": false, "error": "Invalid request data provided" });
        let raw = json!({ "isError": false, "content": [{ "type": "text", "text": inner.to_string() }] });
        let (_, success, err) = extract_cloud_envelope(&unwrap_proxy_reply(raw), "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID");
        assert!(!success);
        assert!(err.contains("Invalid request"));

        let err_reply = json!({ "isError": true, "content": [{ "type": "text", "text": "Composio error: 500" }] });
        assert_eq!(unwrap_proxy_reply(err_reply.clone()), err_reply);
        let plain = json!({ "isError": false, "content": [{ "type": "text", "text": "not json" }] });
        assert_eq!(unwrap_proxy_reply(plain.clone()), plain);
    }

    #[test]
    fn cloud_envelope_lifts_successful_false_to_error() {
        // The CREATE_NOTION_PAGE beta.5 failure returned 200-OK with
        // successful:false + missing-field error in `data`. This MUST surface
        // as isError, otherwise the model retries with the same empty input.
        let raw = json!({
            "data": {
                "message": "Invalid request data provided\n- Following fields are missing: {'title', 'parent_id'}",
                "status_code": 400,
            },
            "successful": false,
            "error": "Invalid request data provided",
        });
        let (_, success, err) = extract_cloud_envelope(&raw, "NOTION_CREATE_NOTION_PAGE");
        assert!(!success, "successful:false must be lifted to a real error");
        assert!(err.contains("Invalid request"));
    }

    #[test]
    fn cloud_envelope_passes_through_200_success() {
        let raw = json!({ "data": { "messages": [] }, "successful": true });
        let (payload, success, _err) = extract_cloud_envelope(&raw, "GMAIL_FETCH_EMAILS");
        assert!(success);
        assert!(payload.contains("messages"));
    }

    #[test]
    fn shape_result_routes_gmail_list_to_envelope() {
        let raw = gmail_list_payload(1);
        let shaped = shape_result("GMAIL_FETCH_EMAILS", &raw, &raw.to_string());
        assert!(!shaped.is_error);
        assert!(shaped.text.contains("messageId") || shaped.text.contains("messages"));
    }

    #[test]
    fn shape_result_routes_single_message_to_body_keeper() {
        let raw = json!({
            "data": {
                "messageId": "m1",
                "messageText": "<p>hello world</p>",
                "from": "a@b.com",
            },
            "successful": true,
        });
        let shaped = shape_result("GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID", &raw, &raw.to_string());
        assert!(shaped.text.contains("hello world"));
    }

    #[test]
    fn only_clear_reads_skip_approval() {
        for read in ["composio__GMAIL_FETCH_EMAILS", "composio__SLACK_LIST_CHANNELS", "composio__NOTION_SEARCH_NOTION_PAGE"] {
            assert!(is_read_only_action(read), "{read}");
        }
        for write in [
            "composio__GMAIL_SEND_EMAIL",
            "composio__GMAIL_REPLY_TO_THREAD",
            "composio__SLACK_SEND_MESSAGE",
            "composio__NOTION_CREATE_PAGE",
            "composio__GOOGLEDRIVE_FIND_AND_REPLACE",
            "composio__HUBSPOT_SOMETHING_NEW",
            // A read word doesn't clear an action that also changes something.
            "composio__GMAIL_MARK_MESSAGE_AS_READ",
            "composio__GITHUB_FIND_AND_MERGE_PULL_REQUEST",
            "composio__ZAPIER_LOOKUP_AND_TRIGGER_ZAP",
            // Verbs that change state even when the name also says "get" or "list".
            "composio__GOOGLECALENDAR_FIND_AND_RENAME_EVENT",
            "composio__GITHUB_GET_REPO_AND_FOLLOW_USER",
            "composio__SLACK_LIST_AND_COMMENT_ON_FILE",
            "composio__AWS_LAMBDA_GET_AND_INVOKE_FUNCTION",
            "composio__TWILIO_LOOKUP_AND_CALL_NUMBER",
            "composio__S3_GET_AND_PUT_OBJECT",
            "composio__HEROKU_GET_AND_RESTART_DYNO",
            "composio__JIRA_SEARCH_AND_TOGGLE_FLAG",
            "composio__EC2_LIST_AND_STOP_INSTANCES",
            "composio__EC2_LIST_AND_START_INSTANCES",
            "composio__OKTA_GET_AND_RESET_PASSWORD",
        ] {
            assert!(!is_read_only_action(write), "{write}");
        }
    }

    #[test]
    fn app_names_read_properly_in_labels() {
        assert_eq!(split_action("MICROSOFT_TEAMS_SEND_MESSAGE"), ("Microsoft Teams".to_string(), "SEND_MESSAGE"));
        assert_eq!(split_action("ONE_DRIVE_LIST_ITEMS"), ("OneDrive".to_string(), "LIST_ITEMS"));
        assert_eq!(split_action("OUTLOOK_SEND_EMAIL"), ("Outlook".to_string(), "SEND_EMAIL"));
    }

    #[test]
    fn approval_text_puts_the_short_fields_first() {
        let text = describe_action(
            "composio__GMAIL_SEND_EMAIL",
            &json!({ "body": "A long message about your invoice", "to": "a@b.com", "user_id": "me", "cc": "" }),
        );
        assert_eq!(text, "Gmail: send email\nTo: a@b.com\nBody: A long message about your invoice");
    }
}
