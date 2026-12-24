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
    #[serde(default)]
    pub html: String,
    /// A widget spec Home draws with its own components (see `SPEC_GUIDE`), instead of `html`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ui: String,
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
    // Same-second widgets (several saved in one reply) keep one order between launches.
    out.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
    out
}

/// Make a widget, or replace the page of an existing one. Saved state is kept
/// across edits, so changing a habit tracker's colours keeps the habit log.
/// A widget is either `html` (a framed page) or `ui` (a spec); saving one clears the other.
pub fn save(id: Option<&str>, title: &str, html: &str, ui: &str) -> Result<Widget, String> {
    let (html, ui) = (html.trim(), ui.trim());
    if html.is_empty() == ui.is_empty() {
        return Err("Give either ui (a widget spec) or html (a page), not both.".into());
    }
    let size = html.len().max(ui.len());
    if size > MAX_HTML {
        return Err(format!("The widget is {} KB; keep it under {} KB.", size / 1000, MAX_HTML / 1000));
    }
    let _g = write_lock();
    let now = chrono::Utc::now().timestamp_millis();
    let w = match id.filter(|s| !s.is_empty()) {
        Some(id) => {
            let old = get(id).ok_or("No widget with that id. Use list_widgets to find it.")?;
            Widget {
                title: if title.trim().is_empty() { old.title } else { title.trim().to_string() },
                html: html.to_string(),
                ui: ui.to_string(),
                updated_at: now,
                ..old
            }
        }
        None => Widget {
            id: uuid::Uuid::new_v4().simple().to_string(),
            title: if title.trim().is_empty() { "Widget".into() } else { title.trim().to_string() },
            html: html.to_string(),
            ui: ui.to_string(),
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

/// zWork's colour tokens (`r g b`, as in the app's index.css) for Parchment,
/// light then dark. Home sends the live values once the frame loads, so other
/// colour schemes apply too; these keep the first paint right.
const TOKENS: [(&str, &str, &str); 15] = [
    ("paper", "242 240 232", "22 22 24"),
    ("paper-raised", "234 232 224", "31 31 34"),
    ("paper-sunken", "246 244 236", "18 18 20"),
    ("ink", "48 46 40", "236 236 234"),
    ("ink-soft", "80 76 68", "213 213 211"),
    ("ink-muted", "110 106 96", "160 160 157"),
    ("ink-faint", "155 150 138", "108 108 106"),
    ("line", "218 214 202", "45 45 49"),
    ("line-soft", "228 224 212", "40 40 44"),
    ("line-strong", "200 196 184", "62 62 66"),
    ("accent", "48 46 40", "236 236 234"),
    ("success", "16 185 129", "52 211 153"),
    ("warning", "245 158 11", "251 191 36"),
    ("error", "239 68 68", "248 113 113"),
    ("info", "59 130 246", "96 165 250"),
];

/// The house style, added after the widget's own CSS: it wins over plain
/// element rules (h2, ul, button) while the widget's own classes still apply.
/// `!important` only where a widget's look fights the card: its own fonts,
/// spaced capitals and backgrounds. Status colours are mixed toward ink
/// (`--tint`) so gains and losses read as text in both themes (4.5:1).
const HOUSE_CSS: &str = r#"
:root{--font:"Inter Variable",Inter,ui-sans-serif,-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif;
--up:color-mix(in oklab,rgb(var(--success)) var(--tint),rgb(var(--ink)));--down:color-mix(in oklab,rgb(var(--error)) var(--tint),rgb(var(--ink)))}
html,body{background:transparent!important}
body{margin:0;padding:2px 14px 14px;color:rgb(var(--ink));font:13px/1.45 var(--font);-webkit-font-smoothing:antialiased;font-variant-numeric:tabular-nums;overflow-wrap:break-word}
*{font-family:var(--font)!important;text-transform:none!important;letter-spacing:normal!important}
:is(code,pre,kbd,samp),:is(code,pre,kbd,samp) *{font-family:ui-monospace,SFMono-Regular,Menlo,monospace!important}
h1,h2,h3,h4,h5,h6{margin:0 0 6px;font-size:13px;font-weight:600;line-height:1.35;color:rgb(var(--ink))}
p{margin:0 0 6px}
small,.muted{color:rgb(var(--ink-muted))}
ul,ol{margin:0;padding:0}
ul{list-style:none}
ol{list-style-position:inside}
li,.rows>*{padding:7px 0;border:0}
li+li,.rows>*+*{border-top:1px solid rgb(var(--line))}
hr{margin:10px 0;border:0;border-top:1px solid rgb(var(--line))}
table{width:100%;border-collapse:collapse}
th,td{padding:7px 0;text-align:left;vertical-align:baseline;border-bottom:1px solid rgb(var(--line))}
th{font-weight:500;color:rgb(var(--ink-muted))}
:is(th,td):last-child:not(:first-child){text-align:right}
tr:last-child>td{border-bottom:0}
button{height:28px;margin:0;padding:0 10px;border:1px solid rgb(var(--line-strong));border-radius:8px;background:rgb(var(--paper));color:rgb(var(--ink));font-size:12.5px;font-weight:500;cursor:pointer;transition:background-color 140ms ease-out,transform 120ms ease-out}
button:hover{background:rgb(var(--paper-sunken))}
button:active{transform:scale(.97)}
button:disabled{opacity:.4;cursor:not-allowed}
:focus-visible{outline:2px solid rgb(var(--accent));outline-offset:2px}
input:not([type=checkbox],[type=radio],[type=range]),select,textarea{height:28px;padding:0 8px;border:1px solid rgb(var(--ink-muted));border-radius:8px;background:rgb(var(--paper));color:rgb(var(--ink));font-size:12.5px}
textarea{height:auto;padding:6px 8px}
input[type=checkbox]{appearance:none;display:inline-grid;place-content:center;width:16px;height:16px;margin:0 8px 0 0;vertical-align:-3px;border:1.5px solid rgb(var(--ink-muted));border-radius:4px;background:transparent;cursor:pointer}
input[type=checkbox]:checked{border-color:rgb(var(--ink));background:rgb(var(--ink))}
input[type=checkbox]:checked::after{content:"";width:8px;height:4px;border:solid rgb(var(--paper));border-width:0 0 2px 2px;transform:translateY(-1px) rotate(-45deg)}
input[type=radio],input[type=range]{accent-color:rgb(var(--ink))}
label{cursor:pointer}
progress{appearance:none;display:block;width:100%;height:4px;border:0;border-radius:2px;background:rgb(var(--line));overflow:hidden}
progress::-webkit-progress-bar{background:rgb(var(--line))}
progress::-webkit-progress-value{background:rgb(var(--ink));border-radius:2px}
progress::-moz-progress-bar{background:rgb(var(--ink))}
.big{font-size:32px;font-weight:600;line-height:1.1;letter-spacing:-.02em!important}
.num{font-variant-numeric:tabular-nums}
.up,.positive,.gain{color:var(--up)}
.down,.negative,.loss{color:var(--down)}
.row{display:flex;align-items:baseline;justify-content:space-between;gap:12px}
@media (prefers-reduced-motion:reduce){button{transition:none}}
"#;

/// A widget page: the bridge first, then the widget, then the house style.
fn page(w: &Widget, dark: bool) -> String {
    // `</` can't appear inside the inline script, or a saved string could close it.
    let state = serde_json::to_string(&w.state).unwrap_or_else(|_| "null".into()).replace("</", "<\\/");
    let title = serde_json::to_string(&w.title).unwrap_or_else(|_| "\"\"".into()).replace('<', "\\u003c");
    let bridge = format!(
        r#"<script>
(function(){{
  var n = 0, waiting = {{}}, font = 0, root = document.documentElement;
  function post(m){{ parent.postMessage(Object.assign({{zwork: 1}}, m), "*"); }}
  function theme(m){{
    root.style.colorScheme = m.dark ? "dark" : "light";
    root.style.setProperty("--tint", m.dark ? "80%" : "45%");
    for (var k in m.tokens || {{}}) root.style.setProperty("--" + k, m.tokens[k]);
    // The app's own font, sent as bytes: the page may not fetch anything.
    if (m.font && !font++) {{ var f = new FontFace("Inter Variable", m.font, {{weight: "100 900"}}); document.fonts.add(f); f.load(); }}
  }}
  addEventListener("message", function(e){{
    var m = e.data || {{}};
    if (e.source !== parent || !m.zwork) return;
    if (m.type === "theme") theme(m);
    else if (waiting[m.reply]) {{ waiting[m.reply](m.data); delete waiting[m.reply]; }}
  }});
  window.zwork = {{
    state: {state},
    save: function(s){{ window.zwork.state = s; post({{type: "save", state: s}}); }},
    quotes: function(symbols){{ return new Promise(function(ok){{ var id = ++n; waiting[id] = ok; post({{type: "quotes", id: id, symbols: symbols}}); }}); }}
  }};
  // The card shows the title already; hide the widget's own copy of it near the top.
  function key(s){{ return (s || "").toLowerCase().replace(/[^\p{{L}}\p{{N}}]+/gu, ""); }}
  var title = key({title});
  function untitle(){{
    var els = document.body ? document.body.querySelectorAll("h1,h2,h3,h4,h5,h6,header,div,span,p,strong,b") : [];
    for (var i = 0; i < els.length && i < 12; i++) if (title && key(els[i].textContent) === title) {{ els[i].style.display = "none"; return; }}
  }}
  function size(){{ post({{type: "height", height: document.documentElement.scrollHeight}}); }}
  addEventListener("DOMContentLoaded", untitle);
  addEventListener("load", function(){{ untitle(); size(); new ResizeObserver(size).observe(document.body); }});
}})();
</script>"#
    );
    let tokens: String = TOKENS
        .iter()
        .map(|(k, light, dark_v)| format!("--{k}:{};", if dark { dark_v } else { light }))
        .collect();
    let style = format!(
        "<style>:root{{color-scheme:{};--tint:{};{tokens}}}{HOUSE_CSS}</style>",
        if dark { "dark" } else { "light" },
        if dark { "80%" } else { "45%" },
    );
    format!("<!doctype html><meta charset=utf-8>{bridge}{}{style}", w.html)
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
         When they ask for one, or to change one, call `save_widget` (with `widget_id` to change an existing one; read it first with `read_widget`). \
         When they ask to add something from the conversation to their Home (\"add this to my Home\"), build a widget that shows it: the numbers, list or plan from your last answer. \
         Two kinds:\n{SPEC_GUIDE}\n\
         Use `html` only for what a spec can't do: something that keeps itself current (a clock, live prices) or that the user ticks or types into. \
         An html page runs with no network: no outside scripts, fonts or images, everything inline. It sits in a card about 340px wide, under the title you give, so don't repeat the title inside.\n\
         zWork styles the page to match the app, in light and dark: font, text colour, headings, lists with no indent and hairlines between rows, tables, buttons, checkboxes and `<progress>`. \
         Write plain HTML and add only layout CSS (flex, grid, gaps). Don't set fonts, colours or backgrounds, and no capitals with letter-spacing. \
         When you need a colour, use the theme's: `rgb(var(--ink))`, `rgb(var(--ink-muted))`, `rgb(var(--line))`, `var(--up)` and `var(--down)`. \
         Classes: `big` for the one large number, `muted` for quiet secondary text, `up` and `down` for gains and losses (with a + or − sign so colour isn't the only cue), `row` for a label on the left and a value on the right. \
         Keep it to one idea: lead with the number or list that matters, short labels, no emoji, icons, badges, gradients or shadows. Keep it current with `setInterval` instead of a Refresh button; add a button only for something the user decides. \
         `window.zwork.state` holds what it saved last; `window.zwork.save(obj)` keeps state (ticks, logs, settings) across restarts; \
         `await window.zwork.quotes([\"AAPL\"])` returns [{{symbol, name, price, change, changePct}}] for live prices. {have}"
    )
}

/// How to write `ui`, with zWork's widget library. Keep in step with WIDGET_LIBRARY in app/src/components/today/GenUI.tsx (genuiSpec.test.ts checks) and in zwork-rs/crates/zwork-app/src/genui.rs (its tests check).
const SPEC_GUIDE: &str = "- `ui` (prefer it for numbers, lists, tables and charts): a short program in OpenUI Lang, one `name = value` statement per line. \
Arguments are positional in the order below; leave optional ones off the end, or write null to skip one. Names can be used before they're defined. \
The page starts at `root`. Values are strings, numbers, true/false/null, [lists] and {objects}. Components:\n\
  Stack(children, direction?) direction \"row\" puts them side by side\n\
  Header(title, subtitle?)\n\
  Metric(label, value, change?) change like \"+4.2%\" or \"-3\"\n\
  Text(text, tone?) tone \"muted\" for quiet text\n\
  List(items) of Item(title, detail?, meta?)\n\
  Table(columns, rows) rows are lists of cells\n\
  BarChart(labels, series) and LineChart(labels, series), series a list of Series(name, values), at most 5\n\
  Progress(label, value, max?)\n\
  Tag(text)\n\
  Buttons(buttons) of Button(label, action), action @ToAssistant(\"what to ask zWork\") or @OpenUrl(\"https://...\")\n\
  Separator()\n\
Example:\n\
  root = Stack([kpis, chart])\n\
  kpis = Stack([Metric(\"Spent\", \"$1,240\", \"+8%\"), Metric(\"Budget left\", \"$760\")], \"row\")\n\
  chart = BarChart([\"Jan\", \"Feb\", \"Mar\"], [Series(\"Spent\", [980, 1150, 1240])])\n\
- `html`: a single self-contained HTML page.";

pub fn tool_schemas() -> Vec<Value> {
    vec![
        json!({
            "name": "save_widget",
            "description": "Add or change a Home widget.\nGive ui (a widget spec, preferred) or html (one self-contained page, inline CSS and JS, no network). With widget_id it replaces that widget.",
            "parameters": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short name shown on the card above the widget; the page itself should not repeat it" },
                    "ui": { "type": "string", "description": "A widget spec in OpenUI Lang, starting with root = ..." },
                    "html": { "type": "string", "description": "The whole page, when a spec can't do it" },
                    "widget_id": { "type": "string", "description": "Change this widget instead of adding one" }
                },
                "required": []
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
            let w = save(Some(id.trim()), &arg("title"), &arg("html"), &arg("ui"))?;
            Ok(format!("{} \"{}\" on Home (id {}).", if id.trim().is_empty() { "Added" } else { "Updated" }, w.title, w.id))
        }
        "read_widget" => {
            let w = get(arg("widget_id").trim()).ok_or("No widget with that id.")?;
            let body = if w.ui.is_empty() { format!("html:\n{}", w.html) } else { format!("ui:\n{}", w.ui) };
            Ok(format!("# {} (id {})\nSaved state: {}\n\n{body}", w.title, w.id, w.state))
        }
        _ => Err(format!("unknown widget tool {name}")),
    }
}

// ─── HTTP ────────────────────────────────────────────────────────────────────

pub async fn list_handler() -> impl IntoResponse {
    let list: Vec<Value> = all()
        .into_iter()
        .map(|w| json!({ "id": w.id, "title": w.title, "updated_at": w.updated_at, "ui": (!w.ui.is_empty()).then_some(&w.ui) }))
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
        // The house style comes after the widget's CSS, with the theme's tokens.
        assert!(p.find("<p>11 days</p>") < p.find("--ink:236 236 234") && p.contains("--tint:80%"));
        assert!(page(&get(&w.id).unwrap(), false).contains("--ink:48 46 40"));
        // A title can't close the bridge either.
        let odd = Widget { title: "</script><b>".into(), ..get(&w.id).unwrap() };
        assert_eq!(page(&odd, false).matches("</script>").count(), 1);

        // Only a well-formed page path skips the token; bad ids never touch disk.
        assert!(is_page_route(&format!("/api/widgets/{}/page", w.id)));
        assert!(!is_page_route("/api/widgets/../settings/page") && !is_page_route("/api/widgets/x/state"));
        assert!(save(Some("../x"), "", "<p>", "").is_err() && get("../x").is_none());
        assert!(save(None, "", "  ", "").is_err() && save(None, "", "<p>", "root = Text(\"x\")").is_err());

        // A spec widget replaces the page, and reads back as a spec.
        run_tool("save_widget", &json!({ "widget_id": w.id, "ui": "root = Metric(\"Days\", 11)" })).unwrap();
        let w3 = get(&w.id).unwrap();
        assert!(w3.html.is_empty() && w3.ui.starts_with("root"));
        assert!(run_tool("read_widget", &json!({ "widget_id": w.id })).unwrap().contains("ui:\nroot = Metric"));

        assert!(delete(&w.id) && all().is_empty());

        let _ = std::fs::remove_dir_all(&home);
        match prev {
            Some(p) => std::env::set_var("ZWORK_HOME", p),
            None => std::env::remove_var("ZWORK_HOME"),
        }
    }
}
