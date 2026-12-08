//! Home widgets: small pages the agent builds from a plain-words description
//! ("a world clock for Tokyo and Lisbon", "a countdown to my trip with a
//! packing list") and the Home page shows. One JSON file per widget in
//! `ZWORK_HOME/widgets/`.
//!
//! A widget is model-written HTML, so it never runs with the app's rights. The
//! page route serves it with a CSP that blocks all network access, the Home
//! page frames it with `sandbox="allow-scripts"` (an opaque origin), and the
//! only way out is `window.zwork`: save its own state, ask for stock quotes.

use axum::{
    extract::{Path, Query},
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Widget {
    pub id: String,
    pub title: String,
    pub html: String,
    /// Whatever the widget saved with `zwork.save()` (a checklist's ticks, a habit log).
    #[serde(default)]
    pub state: Value,
    pub created_at: i64,
    pub updated_at: i64,
}

const MAX_HTML: usize = 200_000;
const MAX_STATE: usize = 100_000;

fn write_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn dir() -> PathBuf {
    let d = crate::paths::home_dir().join("widgets");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn path(id: &str) -> Option<PathBuf> {
    crate::paths::is_safe_id(id).then(|| dir().join(format!("{id}.json")))
}

pub fn get(id: &str) -> Option<Widget> {
    serde_json::from_slice(&std::fs::read(path(id)?).ok()?).ok()
}

fn put(w: &Widget) -> Result<(), String> {
    let p = path(&w.id).ok_or("bad widget id")?;
    crate::paths::replace_file(&p, &serde_json::to_vec_pretty(w).unwrap_or_default()).map_err(|e| e.to_string())
}

/// Oldest first, so new widgets land at the end of Home.
pub fn all() -> Vec<Widget> {
    let Ok(entries) = std::fs::read_dir(dir()) else { return Vec::new() };
    let mut out: Vec<Widget> = entries
        .flatten()
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
        .collect();
    out.sort_by_key(|w| w.created_at);
    out
}

/// Make a widget, or replace the page of an existing one. Saved state is kept
/// across edits, so changing a habit tracker's colours keeps the habit log.
pub fn save(id: Option<&str>, title: &str, html: &str) -> Result<Widget, String> {
    let html = html.trim();
    if html.is_empty() {
        return Err("html is required".into());
    }
    if html.len() > MAX_HTML {
        return Err(format!("The page is {} KB; keep a widget under {} KB.", html.len() / 1000, MAX_HTML / 1000));
    }
    let _g = write_lock();
    let now = chrono::Utc::now().timestamp_millis();
    let w = match id.filter(|s| !s.is_empty()) {
        Some(id) => {
            let old = get(id).ok_or("No widget with that id. Use list_widgets to find it.")?;
            Widget {
                title: if title.trim().is_empty() { old.title } else { title.trim().to_string() },
                html: html.to_string(),
                updated_at: now,
                ..old
            }
        }
        None => Widget {
            id: uuid::Uuid::new_v4().simple().to_string(),
            title: if title.trim().is_empty() { "Widget".into() } else { title.trim().to_string() },
            html: html.to_string(),
            state: Value::Null,
            created_at: now,
            updated_at: now,
        },
    };
    put(&w)?;
    Ok(w)
}

pub fn set_state(id: &str, state: Value) -> Result<(), String> {
    if state.to_string().len() > MAX_STATE {
        return Err("state too large".into());
    }
    let _g = write_lock();
    let mut w = get(id).ok_or("no such widget")?;
    w.state = state;
    put(&w)
}

pub fn delete(id: &str) -> bool {
    let _g = write_lock();
    path(id).is_some_and(|p| std::fs::remove_file(p).is_ok())
}

/// The bridge every widget page gets before its own code.
fn page(w: &Widget, dark: bool) -> String {
    // `</` can't appear inside the inline script, or a saved string could close it.
    let state = serde_json::to_string(&w.state).unwrap_or_else(|_| "null".into()).replace("</", "<\\/");
    let bridge = format!(
        r#"<script>
(function(){{
  var n = 0, waiting = {{}};
  function post(m){{ parent.postMessage(Object.assign({{zwork: 1}}, m), "*"); }}
  addEventListener("message", function(e){{
    var m = e.data || {{}};
    if (e.source === parent && m.zwork && waiting[m.reply]) {{ waiting[m.reply](m.data); delete waiting[m.reply]; }}
  }});
  window.zwork = {{
    state: {state},
    save: function(s){{ window.zwork.state = s; post({{type: "save", state: s}}); }},
    quotes: function(symbols){{ return new Promise(function(ok){{ var id = ++n; waiting[id] = ok; post({{type: "quotes", id: id, symbols: symbols}}); }}); }}
  }};
  function size(){{ post({{type: "height", height: document.documentElement.scrollHeight}}); }}
  addEventListener("load", function(){{ size(); new ResizeObserver(size).observe(document.body); }});
}})();
</script>"#
    );
    // The app's theme, not the OS one, so the frame stays see-through and text fits.
    let style = format!(
        "<style>:root{{color-scheme:{}}}body{{margin:0;font:13px/1.45 -apple-system,BlinkMacSystemFont,system-ui,sans-serif}}</style>",
        if dark { "dark" } else { "light" }
    );
    format!("<!doctype html><meta charset=utf-8>{style}{bridge}{}", w.html)
}

const PAGE_CSP: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; \
     frame-ancestors 'self' tauri://localhost http://tauri.localhost http://localhost:* http://127.0.0.1:*";

pub fn prompt_block() -> String {
    let list = all();
    let have = if list.is_empty() {
        "They have none yet.".to_string()
    } else {
        format!(
            "Theirs now:\n{}",
            list.iter().map(|w| format!("- {} (id {})", w.title, w.id)).collect::<Vec<_>>().join("\n")
        )
    };
    format!(
        "\n\n## Home widgets\nThe user's Home page shows small widgets you build: a world clock, a trip countdown with a checklist, a habit tracker, a market watch. \
         When they ask for one, or to change one, write a single self-contained HTML page and call `save_widget` (with `widget_id` to change an existing one; read it first with `read_widget`). \
         Rules: no network access and no outside scripts, fonts or images: everything inline. It shows in a card about 340px wide, so lay it out for that. Leave the background transparent and use `currentColor` or `light-dark()` for colours (the page's color-scheme follows the app's light or dark theme). \
         `window.zwork.state` holds what it saved last; `window.zwork.save(obj)` keeps state (ticks, logs, settings) across restarts; \
         `await window.zwork.quotes([\"AAPL\"])` returns [{{symbol, name, price, change, changePct}}] for live prices. {have}"
    )
}

pub fn tool_schemas() -> Vec<Value> {
    vec![
        json!({
            "name": "save_widget",
            "description": "Add or change a Home widget.\nWith widget_id it replaces that widget's page. html is one self-contained page (inline CSS and JS, no network).",
            "parameters": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short name shown above the widget" },
                    "html": { "type": "string", "description": "The whole page" },
                    "widget_id": { "type": "string", "description": "Change this widget instead of adding one" }
                },
                "required": ["html"]
            }
        }),
        json!({
            "name": "read_widget",
            "description": "Read a Home widget.\nIts page and saved state, before changing it.",
            "parameters": {
                "type": "object",
                "properties": { "widget_id": { "type": "string" } },
                "required": ["widget_id"]
            }
        }),
    ]
}

pub fn run_tool(name: &str, params: &Value) -> Result<String, String> {
    let arg = |k: &str| params.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    match name {
        "save_widget" => {
            let id = arg("widget_id");
            let w = save(Some(id.trim()), &arg("title"), &arg("html"))?;
            Ok(format!("{} \"{}\" on Home (id {}).", if id.trim().is_empty() { "Added" } else { "Updated" }, w.title, w.id))
        }
        "read_widget" => {
            let w = get(arg("widget_id").trim()).ok_or("No widget with that id.")?;
            Ok(format!("# {} (id {})\nSaved state: {}\n\n{}", w.title, w.id, w.state, w.html))
        }
        _ => Err(format!("unknown widget tool {name}")),
    }
}

// ─── HTTP ────────────────────────────────────────────────────────────────────

pub async fn list_handler() -> impl IntoResponse {
    let list: Vec<Value> = all()
        .into_iter()
        .map(|w| json!({ "id": w.id, "title": w.title, "updated_at": w.updated_at }))
        .collect();
    Json(json!({ "widgets": list }))
}

/// Framed by Home. Exempt from the token check (an iframe can't send headers),
/// so it gives out only the page itself, under a CSP with no network.
#[derive(Deserialize)]
pub struct PageQuery {
    #[serde(default)]
    scheme: String,
}

pub async fn page_handler(Path(id): Path<String>, Query(q): Query<PageQuery>) -> impl IntoResponse {
    match get(&id) {
        Some(w) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CONTENT_SECURITY_POLICY, PAGE_CSP)],
            page(&w, q.scheme == "dark"),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
pub struct StateBody {
    state: Value,
}

pub async fn state_handler(Path(id): Path<String>, Json(b): Json<StateBody>) -> impl IntoResponse {
    match set_state(&id, b.state) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::BAD_REQUEST,
    }
}

pub async fn delete_handler(Path(id): Path<String>) -> impl IntoResponse {
    if delete(&id) { StatusCode::NO_CONTENT } else { StatusCode::NOT_FOUND }
}

/// The page route is the one widget route an iframe loads without the token.
pub fn is_page_route(path: &str) -> bool {
    path.strip_prefix("/api/widgets/")
        .and_then(|rest| rest.strip_suffix("/page"))
        .is_some_and(crate::paths::is_safe_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_save_edit_state_and_page() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("ZWORK_HOME");
        let home = std::env::temp_dir().join(format!("zwork-widgets-{}", uuid::Uuid::new_v4()));
        std::env::set_var("ZWORK_HOME", &home);

        let made = run_tool("save_widget", &json!({ "title": "Trip", "html": "<p>12 days</p>" })).unwrap();
        let w = all().pop().unwrap();
        assert!(made.contains(&w.id) && made.starts_with("Added"));

        // State survives an edit; a blank title keeps the old one.
        set_state(&w.id, json!({ "packed": ["passport"] })).unwrap();
        run_tool("save_widget", &json!({ "widget_id": w.id, "html": "<p>11 days</p>" })).unwrap();
        let w2 = get(&w.id).unwrap();
        assert_eq!((w2.title.as_str(), w2.html.as_str()), ("Trip", "<p>11 days</p>"));
        assert_eq!(w2.state["packed"][0], "passport");
        assert!(prompt_block().contains(&format!("Trip (id {})", w.id)));

        // A saved `</script>` can't break out of the bridge.
        set_state(&w.id, json!("</script><script>alert(1)")).unwrap();
        let p = page(&get(&w.id).unwrap(), true);
        assert_eq!(p.matches("</script>").count(), 1, "{p}");

        // Only a well-formed page path skips the token; bad ids never touch disk.
        assert!(is_page_route(&format!("/api/widgets/{}/page", w.id)));
        assert!(!is_page_route("/api/widgets/../settings/page") && !is_page_route("/api/widgets/x/state"));
        assert!(save(Some("../x"), "", "<p>").is_err() && get("../x").is_none());
        assert!(save(None, "", "  ").is_err());

        assert!(delete(&w.id) && all().is_empty());

        let _ = std::fs::remove_dir_all(&home);
        match prev {
            Some(p) => std::env::set_var("ZWORK_HOME", p),
            None => std::env::remove_var("ZWORK_HOME"),
        }
    }
}
