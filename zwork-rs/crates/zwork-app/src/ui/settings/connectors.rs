//! Settings -> Connectors: the apps zWork can work in for you.
//! Mirrors the React `ConnectorsPage` (Composio apps: connected accounts and a
//! searchable catalog) and `McpConnectors` (custom MCP servers: add, edit,
//! turn on/off, reconnect, remove, import from other AI apps).
//!
//! State lives here, like `computer.rs`: the page polls while it is open and
//! stops when you leave it.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use gpui_kit::component::input::TextareaState;
use serde_json::Value;

use super::*;
use crate::api::{ApiError, ApiResult};
use crate::runtime::runtime;

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

/// A backend error as a sentence a person can read: the `error` field of a
/// JSON body when there is one, never a raw status line.
pub(crate) fn error_text(e: &ApiError) -> String {
    match e {
        ApiError::Network(_) => "Couldn't reach zWork. Check that it's running and try again.".into(),
        ApiError::Status { status, body } => serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                let b = body.trim();
                if b.is_empty() || b.len() > 200 || b.starts_with('<') {
                    format!("Something went wrong (error {status}). Try again.")
                } else {
                    b.to_string()
                }
            }),
        ApiError::Other(s) => s.clone(),
    }
}

/// MCP endpoints answer 200 with `success:false, error` on failure; treat that
/// the same as an HTTP error.
pub(crate) fn checked(r: ApiResult<Value>) -> Result<Value, String> {
    let v = r.map_err(|e| error_text(&e))?;
    let failed = v.get("success").and_then(Value::as_bool) == Some(false) || v.get("ok").and_then(Value::as_bool) == Some(false);
    if failed {
        return Err(v
            .get("error")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("Something went wrong. Try again.")
            .to_string());
    }
    Ok(v)
}

/// React's `friendlyConnectError`.
pub(crate) fn friendly_connect_error(msg: &str) -> String {
    let low = msg.to_lowercase();
    if low.contains("composio_auth_config_not_found") {
        "This app isn't ready to connect yet. Please try again later.".into()
    } else if low.contains("sign in") || low.contains("401") || low.contains("access_denied") {
        "Sign in to zWork first, then connect your apps.".into()
    } else if low.contains("composio_unreachable") || low.contains("failed to fetch") || low.contains("couldn't reach") {
        "Couldn't reach zWork. Check your internet connection and try again.".into()
    } else if !msg.trim().is_empty() && !msg.contains('_') {
        msg.trim().to_string()
    } else {
        "Something went wrong connecting this app. Please try again.".into()
    }
}

/// Split a command line into words, honouring '…' and "…" quotes.
pub(crate) fn split_command_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    for ch in line.trim().chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                has = true;
            }
            None if ch.is_whitespace() => {
                if !cur.is_empty() || has {
                    out.push(std::mem::take(&mut cur));
                }
                has = false;
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() || has {
        out.push(cur);
    }
    out
}

/// The inverse of [`split_command_line`], for editing a saved server.
pub(crate) fn join_command_line(words: &[String]) -> String {
    words
        .iter()
        .map(|w| {
            if !w.is_empty() && !w.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'') {
                w.clone()
            } else if w.contains('"') {
                format!("'{w}'")
            } else {
                format!("\"{w}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `KEY=value` (or `Name: value`) lines into an object.
pub(crate) fn parse_pairs(text: &str, sep: char) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for line in text.lines() {
        if let Some(i) = line.find(sep) {
            let k = line[..i].trim();
            if i > 0 && !k.is_empty() {
                out.insert(k.to_string(), Value::String(line[i + 1..].trim().to_string()));
            }
        }
    }
    out
}

fn pairs_text(v: Option<&Value>, sep: &str) -> String {
    v.and_then(Value::as_object)
        .map(|o| o.iter().map(|(k, v)| format!("{k}{sep}{}", v.as_str().unwrap_or_default())).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

fn clean_name(s: &str) -> String {
    let mut s = s.to_lowercase();
    if s.starts_with('@') {
        if let Some(i) = s.find('/') {
            s = s[i + 1..].to_string();
        }
    }
    for p in ["mcp-server-", "server-"] {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest.to_string();
            break;
        }
    }
    for suf in ["-mcp-server", "-mcp", "-server"] {
        if let Some(rest) = s.strip_suffix(suf) {
            s = rest.to_string();
            break;
        }
    }
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(40).collect()
}

/// A readable default name from a package or a web address (React `suggestName`).
pub(crate) fn suggest_name(kind: AddKind, command_line: &str, url: &str) -> String {
    if kind == AddKind::Web {
        let Ok(u) = reqwest::Url::parse(url.trim()) else { return String::new() };
        let host = u.host_str().unwrap_or_default();
        let host = ["www.", "mcp.", "api."].iter().find_map(|p| host.strip_prefix(p)).unwrap_or(host);
        return clean_name(host.split('.').next().unwrap_or_default());
    }
    const LAUNCHERS: [&str; 11] = ["npx", "uvx", "bunx", "pnpx", "node", "python", "python3", "uv", "run", "docker", "deno"];
    let words = split_command_line(command_line);
    let Some((cmd, rest)) = words.split_first() else { return String::new() };
    let pkg = rest
        .iter()
        .find(|p| !p.starts_with('-') && !LAUNCHERS.contains(&p.as_str()) && !p.starts_with(['~', '.', '/']))
        .cloned()
        .unwrap_or_else(|| cmd.rsplit('/').next().unwrap_or_default().to_string());
    // drop `@version`
    let pkg = match pkg.rfind('@') {
        Some(i) if i > 0 && !pkg[i + 1..].contains('/') => pkg[..i].to_string(),
        _ => pkg,
    };
    clean_name(&pkg)
}

/// Names may only hold letters, digits, `_` and `-`.
fn sanitize_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out
}

/// Editing re-saves the whole entry, so keep what the form doesn't show
/// (enabled, timeout, cwd, transport type) and drop the other transport's keys.
pub(crate) fn merge_config(existing: &Value, new: Value) -> Value {
    let mut out = existing.as_object().cloned().unwrap_or_default();
    let program = new.get("command").is_some();
    let stale: &[&str] = if program { &["url", "headers", "type"] } else { &["command", "args", "env", "cwd"] };
    for k in stale {
        out.remove(*k);
    }
    if let Value::Object(n) = new {
        for (k, v) in n {
            let empty = v.as_object().is_some_and(|o| o.is_empty());
            if empty {
                out.remove(&k);
            } else {
                out.insert(k, v);
            }
        }
    }
    Value::Object(out)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Account {
    pub app: String,
    pub name: String,
    pub active: bool,
}

/// One row per app (an active connection wins), half-finished sign-ins
/// dropped, sorted by name: React `ConnectedAccounts`.
pub(crate) fn accounts_from(v: &Value) -> Vec<Account> {
    let mut out: Vec<Account> = Vec::new();
    for a in v.get("accounts").and_then(Value::as_array).into_iter().flatten() {
        let status = a.get("status").and_then(Value::as_str).unwrap_or_default();
        if status == "INITIATED" || status == "INITIALIZING" {
            continue;
        }
        let app = a.get("app").and_then(Value::as_str).unwrap_or_default().to_lowercase();
        if app.is_empty() {
            continue;
        }
        let name = a.get("app_name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(&app).to_string();
        let active = status == "ACTIVE";
        match out.iter_mut().find(|x| x.app == app) {
            Some(x) => x.active |= active,
            None => out.push(Account { app, name, active }),
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Toolkit {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub categories: Vec<String>,
    pub oauth: bool,
}

/// `/api/composio/catalog` `{toolkits}`, or `/api/composio/apps` `{apps}` as the fallback.
pub(crate) fn toolkits_from(v: &Value) -> Vec<Toolkit> {
    let s = |t: &Value, k: &str| t.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(list) = v.get("toolkits").and_then(Value::as_array) {
        return list
            .iter()
            .filter(|t| !s(t, "slug").is_empty())
            .map(|t| Toolkit {
                slug: s(t, "slug").to_lowercase(),
                name: s(t, "name"),
                description: s(t, "description"),
                categories: t
                    .get("categories")
                    .and_then(Value::as_array)
                    .map(|c| c.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
                oauth: t
                    .get("auth")
                    .and_then(Value::as_array)
                    .is_none_or(|a| a.iter().filter_map(Value::as_str).any(|x| x.contains("OAUTH"))),
            })
            .collect();
    }
    v.get("apps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|a| !s(a, "id").is_empty())
        .map(|a| Toolkit {
            slug: s(a, "id").to_lowercase(),
            name: s(a, "name"),
            description: String::new(),
            categories: Vec::new(),
            oauth: true,
        })
        .collect()
}

const POPULAR: [&str; 11] = [
    "gmail",
    "outlook",
    "googlecalendar",
    "googledrive",
    "one_drive",
    "excel",
    "slack",
    "microsoft_teams",
    "notion",
    "quickbooks",
    "xero",
];
const SEARCH_LIMIT: usize = 25;

/// Popular apps when the search is empty, otherwise matches on name, id,
/// description or category. The bool says the list was cut short.
pub(crate) fn visible_toolkits<'a>(all: &'a [Toolkit], query: &str) -> (Vec<&'a Toolkit>, bool) {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (POPULAR.iter().filter_map(|p| all.iter().find(|t| t.slug == *p)).collect(), false);
    }
    let hits: Vec<&Toolkit> = all
        .iter()
        .filter(|t| {
            t.name.to_lowercase().contains(&q)
                || t.slug.contains(&q)
                || t.description.to_lowercase().contains(&q)
                || t.categories.iter().any(|c| c.to_lowercase().contains(&q))
        })
        .collect();
    let more = hits.len() > SEARCH_LIMIT;
    (hits.into_iter().take(SEARCH_LIMIT).collect(), more)
}

fn blurb(t: &Toolkit) -> String {
    let d = t.description.trim();
    if d.is_empty() {
        return format!("Use {} from zWork", t.name);
    }
    match d.find(". ") {
        Some(i) => d[..=i].to_string(),
        None => d.to_string(),
    }
}

fn how_it_connects(t: &Toolkit) -> String {
    if t.oauth {
        format!("You sign in to {} in your browser and choose what to allow. zWork never sees your password.", t.name)
    } else {
        format!(
            "Your browser opens a page where you paste a key from your {} account. zWork never sees your password.",
            t.name
        )
    }
}

fn server_badge(s: &Value) -> (&'static str, Tone) {
    let enabled = s.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    match s.get("state").and_then(Value::as_str).unwrap_or("idle") {
        _ if !enabled => ("Off", Tone::Neutral),
        "connected" => ("Connected", Tone::Success),
        "connecting" => ("Starting", Tone::Neutral),
        "error" => ("Can't connect", Tone::Error),
        "disabled" => ("Off", Tone::Neutral),
        _ => ("Waiting", Tone::Neutral),
    }
}

/// Keep reading the list while a server is starting up.
fn servers_settling(servers: &[Value]) -> bool {
    servers.iter().any(|s| {
        let enabled = s.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let st = s.get("state").and_then(Value::as_str).unwrap_or("idle");
        st == "connecting" || (enabled && st == "idle")
    })
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AddKind {
    Paste,
    Program,
    Web,
}

struct Form {
    kind: AddKind,
    /// The server being edited and its saved config.
    editing: Option<(String, Value)>,
    busy: bool,
    error: Option<String>,
    /// Saved, but the connection failed: the primary button now says Done.
    saved: bool,
}

struct Import {
    source: String,
    label: String,
    picked: Vec<String>,
    busy: bool,
    error: Option<String>,
}

#[derive(Default)]
struct State {
    servers: Option<Vec<Value>>,
    servers_error: Option<String>,
    sources: Vec<Value>,
    /// Errors from turning a server on/off, removing or reconnecting it.
    mcp_error: Option<String>,
    /// Servers whose details are open.
    open: Vec<String>,
    /// Servers with a request in flight.
    busy: Vec<String>,
    form: Option<Form>,
    import: Option<Import>,

    status: Option<Value>,
    accounts: Vec<Account>,
    catalog: Option<Vec<Toolkit>>,
    catalog_error: bool,
    /// App with a connect/disconnect request in flight.
    app_busy: Option<String>,
    app_error: Option<(String, String)>,
    /// App the person is signing in to in the browser, and polls left.
    waiting: Option<(String, u32)>,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut g);
    g.dirty = true;
    r
}

fn fetch_servers(api: crate::api::Api) {
    runtime().spawn(async move {
        let r = api.mcp_servers().await;
        with(|s| match r {
            Ok(v) => {
                s.servers = Some(v.get("servers").and_then(Value::as_array).cloned().unwrap_or_default());
                s.servers_error = None;
            }
            Err(e) => s.servers_error = Some(error_text(&e)),
        });
    });
}

fn fetch_discover(api: crate::api::Api) {
    runtime().spawn(async move {
        // Optional: other apps' servers; a failure just hides the chips.
        if let Ok(v) = api.mcp_discover().await {
            with(|s| s.sources = v.get("sources").and_then(Value::as_array).cloned().unwrap_or_default());
        }
    });
}

fn fetch_accounts(api: crate::api::Api) {
    runtime().spawn(async move {
        let (status, accounts) = (api.composio_status().await, api.composio_accounts().await);
        with(|s| {
            if let Ok(v) = status {
                s.status = Some(v);
            }
            if let Ok(v) = accounts {
                s.accounts = accounts_from(&v);
                if let Some((app, _)) = &s.waiting {
                    if s.accounts.iter().any(|a| &a.app == app && a.active) {
                        s.waiting = None;
                    }
                }
            }
        });
    });
}

fn fetch_catalog(api: crate::api::Api) {
    with(|s| s.catalog_error = false);
    runtime().spawn(async move {
        let mut list = api.composio_catalog().await.map(|v| toolkits_from(&v)).unwrap_or_default();
        if list.is_empty() {
            list = api.composio_apps().await.map(|v| toolkits_from(&v)).unwrap_or_default();
        }
        with(|s| {
            s.catalog_error = list.is_empty();
            s.catalog = Some(list);
        });
    });
}

#[derive(Clone)]
struct Inputs {
    paste: Entity<TextareaState>,
    name: Entity<InputState>,
    command: Entity<InputState>,
    env: Entity<TextareaState>,
    url: Entity<InputState>,
    headers: Entity<TextareaState>,
    search: Entity<InputState>,
}

thread_local! {
    static INPUTS: RefCell<Option<Inputs>> = const { RefCell::new(None) };
}

fn inputs(window: &mut Window, cx: &mut Context<Root>) -> Inputs {
    if let Some(i) = INPUTS.with(|i| i.borrow().clone()) {
        return i;
    }
    let ta = |ph: &'static str, window: &mut Window, cx: &mut Context<Root>| {
        cx.new(|cx| TextareaState::new(window, cx).placeholder(ph).auto_grow(2, 8))
    };
    let i = Inputs {
        paste: ta("{ \"mcpServers\": { … } }", window, cx),
        name: cx.new(|cx| InputState::new(window, cx).placeholder("my-connector")),
        command: cx.new(|cx| InputState::new(window, cx).placeholder("npx -y @modelcontextprotocol/server-filesystem ~/Documents")),
        env: ta("API_KEY=…", window, cx),
        url: cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/mcp")),
        headers: ta("Authorization: Bearer …", window, cx),
        search: cx.new(|cx| InputState::new(window, cx).placeholder("Search apps")),
    };
    cx.observe(&i.search, |_this, _e, cx| cx.notify()).detach();
    INPUTS.with(|x| *x.borrow_mut() = Some(i.clone()));
    i
}

pub(super) fn error_line(p: &Palette, msg: String) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(8.))
        .w_full()
        .px(px(12.))
        .py(px(9.))
        .rounded(px(10.))
        .bg(alpha(p.error, 0.08))
        .border_1()
        .border_color(alpha(p.error, 0.25))
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(p.error)
        .child(widgets::icon(IconName::CircleAlert, p.error, 13.))
        .child(div().flex_1().min_w_0().child(msg))
        .into_any_element()
}

pub(super) fn muted(p: &Palette, text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_muted).child(text.into())
}

fn field_label(p: &Palette, label: &str, hint: Option<&str>, control: AnyElement) -> AnyElement {
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .w_full()
        .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(label.to_string()))
        .child(control);
    if let Some(h) = hint {
        col = col.child(div().text_size(px(11.5)).text_color(p.ink_muted).child(h.to_string()));
    }
    col.into_any_element()
}

impl Root {
    /// Load everything and keep it fresh while this page is open.
    pub(crate) fn connectors_open(&mut self, cx: &mut Context<Self>) {
        fetch_servers(self.api.clone());
        fetch_discover(self.api.clone());
        fetch_accounts(self.api.clone());
        if STATE.lock().unwrap_or_else(|e| e.into_inner()).catalog.as_ref().is_none_or(|c| c.is_empty()) {
            fetch_catalog(self.api.clone());
        }
        if self.connectors_poll.is_some() {
            return;
        }
        self.connectors_poll = Some(cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                tick += 1;
                let alive = this
                    .update(cx, |root, cx| {
                        if root.view != View::Settings || root.settings_tab != SettingsTab::Connectors {
                            root.connectors_poll = None;
                            return false;
                        }
                        let (settling, waiting) = {
                            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                            let settling = g.servers.as_deref().is_some_and(servers_settling);
                            if tick % 6 == 0 {
                                if let Some((_, left)) = g.waiting.as_mut() {
                                    *left = left.saturating_sub(1);
                                    if *left == 0 {
                                        g.waiting = None;
                                        g.dirty = true;
                                    }
                                }
                            }
                            (settling, g.waiting.is_some())
                        };
                        if settling && tick % 3 == 0 {
                            fetch_servers(root.api.clone());
                        }
                        if waiting && tick % 6 == 0 {
                            fetch_accounts(root.api.clone());
                        }
                        let dirty = std::mem::take(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()).dirty);
                        if dirty {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    /// Run a server action, then reread the list. Failures show on the page.
    fn mcp_action<F>(&mut self, name: String, f: F)
    where
        F: FnOnce(crate::api::Api, String) -> std::pin::Pin<Box<dyn std::future::Future<Output = ApiResult<Value>> + Send>>,
    {
        with(|s| {
            s.busy.push(name.clone());
            s.mcp_error = None;
        });
        let api = self.api.clone();
        let fut = f(api.clone(), name.clone());
        runtime().spawn(async move {
            let r = checked(fut.await);
            with(|s| {
                s.busy.retain(|n| n != &name);
                if let Err(e) = r {
                    s.mcp_error = Some(e);
                }
            });
            fetch_servers(api.clone());
            fetch_discover(api);
        });
    }

    fn mcp_open_form(&mut self, editing: Option<(String, Value)>, window: &mut Window, cx: &mut Context<Self>) {
        let i = inputs(window, cx);
        let cfg = editing.as_ref().map(|(_, c)| c.clone()).unwrap_or(Value::Null);
        let kind = if editing.is_none() {
            AddKind::Paste
        } else if cfg.get("command").is_some() {
            AddKind::Program
        } else {
            AddKind::Web
        };
        let mut cmd: Vec<String> = cfg.get("command").and_then(Value::as_str).map(str::to_string).into_iter().collect();
        cmd.extend(cfg.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
        let name = editing.as_ref().map(|(n, _)| n.clone()).unwrap_or_default();
        let url = cfg.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
        let (env, headers) = (pairs_text(cfg.get("env"), "="), pairs_text(cfg.get("headers"), ": "));
        let cmd = join_command_line(&cmd);
        i.paste.update(cx, |s, cx| s.set_value("", window, cx));
        i.name.update(cx, |s, cx| s.set_value(name, window, cx));
        i.command.update(cx, |s, cx| s.set_value(cmd, window, cx));
        i.env.update(cx, |s, cx| s.set_value(env, window, cx));
        i.url.update(cx, |s, cx| s.set_value(url, window, cx));
        i.headers.update(cx, |s, cx| s.set_value(headers, window, cx));
        with(|s| {
            s.import = None;
            s.form = Some(Form { kind, editing, busy: false, error: None, saved: false });
        });
    }

    fn mcp_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let i = inputs(window, cx);
        let (kind, editing) = {
            let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            match &g.form {
                Some(f) => (f.kind, f.editing.clone()),
                None => return,
            }
        };
        let fail = |msg: &str| with(|s| s.form.iter_mut().for_each(|f| f.error = Some(msg.to_string())));
        let text = |e: &Entity<InputState>, cx: &Context<Self>| e.read(cx).value().to_string();
        let area = |e: &Entity<TextareaState>, cx: &Context<Self>| e.read(cx).value().to_string();
        let body = if kind == AddKind::Paste {
            let paste = area(&i.paste, cx);
            if paste.trim().is_empty() {
                return fail("Paste the setup text from the app's instructions.");
            }
            json!({ "paste": paste })
        } else {
            let (command_line, url) = (text(&i.command, cx), text(&i.url, cx));
            let typed = text(&i.name, cx);
            let name = match &editing {
                Some((n, _)) => n.clone(),
                None if typed.trim().is_empty() => sanitize_name(&suggest_name(kind, &command_line, &url)),
                None => sanitize_name(&typed),
            };
            if name.is_empty() {
                return fail("Give this connector a name.");
            }
            let config = if kind == AddKind::Program {
                let words = split_command_line(&command_line);
                let Some((command, args)) = words.split_first() else {
                    return fail("Enter the program that starts it.");
                };
                json!({ "command": command, "args": args, "env": parse_pairs(&area(&i.env, cx), '=') })
            } else {
                let u = url.trim();
                let lower = u.to_lowercase();
                if !(lower.starts_with("http://") || lower.starts_with("https://")) {
                    return fail("Enter the full web address (https://…).");
                }
                json!({ "url": u, "headers": parse_pairs(&area(&i.headers, cx), ':') })
            };
            let config = match &editing {
                Some((_, old)) => merge_config(old, config),
                None => merge_config(&Value::Null, config),
            };
            json!({ "name": name, "config": config })
        };
        with(|s| {
            if let Some(f) = s.form.as_mut() {
                f.busy = true;
                f.error = None;
            }
        });
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = api.mcp_add(body).await.map_err(|e| error_text(&e));
            let failed: Vec<String> = r
                .as_ref()
                .ok()
                .and_then(|v| v.get("results").and_then(Value::as_array))
                .into_iter()
                .flatten()
                .filter(|x| x.get("ok").and_then(Value::as_bool) == Some(false))
                .map(|x| {
                    format!(
                        "{}: {}",
                        x.get("name").and_then(Value::as_str).unwrap_or("server"),
                        x.get("error").and_then(Value::as_str).unwrap_or("no answer")
                    )
                })
                .collect();
            let r = r.and_then(|v| match v.get("error").and_then(Value::as_str) {
                Some(e) if !e.is_empty() => Err(e.to_string()),
                _ => Ok(v),
            });
            with(|s| match r {
                Err(e) => {
                    if let Some(f) = s.form.as_mut() {
                        f.busy = false;
                        f.error = Some(e);
                    }
                }
                Ok(_) if !failed.is_empty() => {
                    if let Some(f) = s.form.as_mut() {
                        f.busy = false;
                        f.saved = true;
                        f.error = Some(format!("Saved, but couldn't connect to {}", failed.join("\n")));
                    }
                }
                Ok(_) => s.form = None,
            });
            fetch_servers(api.clone());
            fetch_discover(api);
        });
    }

    fn mcp_import_submit(&mut self) {
        let Some((source, picked)) = with(|s| {
            let imp = s.import.as_mut()?;
            imp.busy = true;
            imp.error = None;
            Some((imp.source.clone(), imp.picked.clone()))
        }) else {
            return;
        };
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = checked(api.mcp_import(&source, &picked).await);
            with(|s| match r {
                Ok(_) => s.import = None,
                Err(e) => {
                    if let Some(imp) = s.import.as_mut() {
                        imp.busy = false;
                        imp.error = Some(if e.is_empty() { "Import failed.".into() } else { e });
                    }
                }
            });
            fetch_servers(api.clone());
            fetch_discover(api);
        });
    }

    fn composio_connect_app(&mut self, slug: String) {
        with(|s| {
            s.app_busy = Some(slug.clone());
            s.app_error = None;
        });
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = api.composio_connect(&slug).await;
            let url = r.as_ref().ok().and_then(|v| v.get("url").and_then(Value::as_str)).map(str::to_string);
            let err = match (&r, &url) {
                (Err(e), _) => Some(friendly_connect_error(&error_text(e))),
                (Ok(v), None) => Some(friendly_connect_error(v.get("error").and_then(Value::as_str).unwrap_or_default())),
                (Ok(_), Some(u)) => open_url(u).err().map(|_| "Couldn't open your browser. Try again.".to_string()),
            };
            with(|s| {
                s.app_busy = None;
                match err {
                    Some(e) => s.app_error = Some((slug.clone(), e)),
                    // 40 checks, 3 s apart: two minutes to finish signing in.
                    None => s.waiting = Some((slug.clone(), 40)),
                }
            });
        });
    }

    fn composio_disconnect_app(&mut self, slug: String) {
        with(|s| {
            s.app_busy = Some(slug.clone());
            s.app_error = None;
        });
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = checked(api.composio_disconnect(&slug).await);
            with(|s| {
                s.app_busy = None;
                if let Err(e) = r {
                    s.app_error = Some((slug.clone(), e));
                }
            });
            fetch_accounts(api);
        });
    }

    pub(super) fn settings_connectors(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let i = inputs(window, cx);
        let col = div().flex().flex_col().gap(px(28.)).w_full().child(panel_header(
            &p,
            "Connectors",
            "Connect the apps you use and zWork can work in them for you.",
        ));
        let apps = self.connectors_apps(&i, cx);
        let servers = self.connectors_servers(&i, cx);
        col.children(apps).child(servers).into_any_element()
    }

    fn connectors_apps(&self, i: &Inputs, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let (status, accounts, catalog, catalog_error) = (g.status.clone(), g.accounts.clone(), g.catalog.clone(), g.catalog_error);
        let (app_busy, app_error, waiting) = (g.app_busy.clone(), g.app_error.clone(), g.waiting.as_ref().map(|w| w.0.clone()));
        drop(g);
        let busy = app_busy.is_some();
        let app_err = |slug: &str| app_error.as_ref().filter(|(s, _)| s == slug).map(|(_, e)| e.clone());

        // What zWork can use
        let mut card = settings_card(&p);
        if let Some(st) = &status {
            if st.get("available").and_then(Value::as_bool) == Some(false) {
                card = card.child(muted(&p, "Sign in to zWork to connect your apps.").py(px(12.)));
            }
        }
        if accounts.is_empty() {
            card = card.child(muted(&p, "No apps connected yet. Pick one below.").py(px(14.)));
        }
        for (n, a) in accounts.iter().enumerate() {
            if n > 0 {
                card = card.child(divider(&p));
            }
            let mut right = div().flex().flex_row().items_center().gap(px(8.));
            right = right.child(if a.active {
                badge(&p, "Connected", Tone::Success)
            } else {
                badge(&p, "Needs reconnecting", Tone::Warning)
            });
            if app_busy.as_deref() == Some(a.app.as_str()) {
                right = right.child(muted(&p, "One moment…"));
            } else if a.active {
                let slug = a.app.clone();
                right = right.children(confirm_action_button(
                    format!("conn_disconnect_{}", a.app),
                    format!("conn_disconnect:{}", a.app),
                    "Disconnect",
                    "Yes, disconnect",
                    &p,
                    cx,
                    move |this, _w, cx| {
                        this.composio_disconnect_app(slug.clone());
                        cx.notify();
                    },
                ));
            } else {
                let slug = a.app.clone();
                right = right.child(widgets::button(
                    format!("conn_reconnect_{}", a.app),
                    "Reconnect",
                    BtnKind::Secondary,
                    &p,
                    busy,
                    cx,
                    move |this, _w, cx| {
                        this.composio_connect_app(slug.clone());
                        cx.notify();
                    },
                ));
            }
            let desc = if ui_confirming(&a.app) {
                format!("zWork will stop using {}. You can connect it again any time.", a.name)
            } else {
                String::new()
            };
            card = card.child(self.setting_row(&a.name, &desc, right.into_any_element()));
            if let Some(e) = app_err(&a.app) {
                card = card.child(div().pb(px(12.)).child(error_line(&p, e)));
            }
        }
        let tools = status.as_ref().and_then(|s| s.get("tool_count").and_then(Value::as_u64)).unwrap_or(0);
        let active = accounts.iter().filter(|a| a.active).count();
        let hint = if active > 0 && tools > 0 {
            format!(
                "zWork can read and act in these apps for you. Disconnect one and it stops straight away. {tools} tools active across {active} app{}.",
                if active == 1 { "" } else { "s" }
            )
        } else {
            "zWork can read and act in these apps for you. Disconnect one and it stops straight away.".to_string()
        };
        let used = group(&p, "What zWork can use", Some(&hint), card);

        // Catalog
        let query = i.search.read(cx).value().to_string();
        let mut card = settings_card(&p).child(div().pt(px(14.)).pb(px(6.)).child(widgets::input_box(&p, &i.search)));
        match &catalog {
            None => card = card.child(muted(&p, "Loading apps…").py(px(14.))),
            Some(_) if catalog_error => {
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .py(px(14.))
                        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child("Couldn't load apps"))
                        .child(muted(&p, "Check your internet connection and try again."))
                        .child(div().flex().child(widgets::button(
                            "conn_catalog_retry",
                            "Try again",
                            BtnKind::Secondary,
                            &p,
                            false,
                            cx,
                            |this, _w, cx| {
                                fetch_catalog(this.api.clone());
                                cx.notify();
                            },
                        ))),
                );
            }
            Some(all) => {
                let (shown, more) = visible_toolkits(all, &query);
                if shown.is_empty() {
                    card = card.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .py(px(14.))
                            .child(div().text_size(px(13.)).text_color(p.ink).child(format!("No apps match “{}”", query.trim())))
                            .child(muted(&p, "Try the app's name, or a word for what it does, like invoices or calendar.")),
                    );
                }
                for (n, t) in shown.iter().enumerate() {
                    if n > 0 {
                        card = card.child(divider(&p));
                    }
                    let connected = accounts.iter().any(|a| a.app == t.slug && a.active);
                    let is_waiting = waiting.as_deref() == Some(t.slug.as_str());
                    let control = if connected {
                        badge(&p, "Connected", Tone::Success)
                    } else {
                        let slug = t.slug.clone();
                        let label = if app_busy.as_deref() == Some(t.slug.as_str()) {
                            "Opening…"
                        } else if is_waiting {
                            "Open again"
                        } else {
                            "Connect"
                        };
                        widgets::button(
                            format!("conn_connect_{}", t.slug),
                            label,
                            if is_waiting { BtnKind::Secondary } else { BtnKind::Primary },
                            &p,
                            busy,
                            cx,
                            move |this, _w, cx| {
                                this.composio_connect_app(slug.clone());
                                cx.notify();
                            },
                        )
                    };
                    let desc = if is_waiting {
                        format!("Finish in your browser. {}", how_it_connects(t))
                    } else {
                        blurb(t)
                    };
                    card = card.child(self.setting_row(&t.name, &desc, control));
                    if let Some(e) = app_err(&t.slug) {
                        card = card.child(div().pb(px(12.)).child(error_line(&p, e)));
                    }
                }
                if more {
                    card = card.child(divider(&p)).child(muted(&p, "Showing the first 25. Type more to narrow it down.").py(px(12.)));
                }
                card = card.child(div().h(px(4.)));
            }
        }
        let title = if query.trim().is_empty() { "Popular for office work" } else { "Apps" };
        let hint = catalog.as_ref().filter(|c| !c.is_empty()).map(|c| format!("{} apps to choose from. Search to find the rest.", c.len()));
        vec![used, group(&p, title, hint.as_deref(), card)]
    }

    fn connectors_servers(&self, i: &Inputs, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let servers = g.servers.clone();
        let servers_error = g.servers_error.clone();
        let mcp_error = g.mcp_error.clone();
        let open = g.open.clone();
        let busy = g.busy.clone();
        let sources = g.sources.clone();
        let form = g.form.as_ref().map(|f| (f.kind, f.editing.as_ref().map(|e| e.0.clone()), f.busy, f.error.clone(), f.saved));
        let import = g.import.as_ref().map(|m| (m.source.clone(), m.label.clone(), m.picked.clone(), m.busy, m.error.clone()));
        drop(g);

        let mut card = settings_card(&p);

        // Actions and "Found servers in"
        let mut bar = div().flex().flex_row().flex_wrap().items_center().gap(px(8.)).py(px(12.));
        let importable: Vec<(String, String, Vec<String>)> = sources
            .iter()
            .filter_map(|src| {
                let names: Vec<String> = src
                    .get("servers")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|x| !x.get("already_added").and_then(Value::as_bool).unwrap_or(false))
                    .filter_map(|x| x.get("name").and_then(Value::as_str).map(str::to_string))
                    .collect();
                let id = src.get("id").and_then(Value::as_str)?.to_string();
                let label = src.get("label").and_then(Value::as_str).unwrap_or(&id).to_string();
                (!names.is_empty()).then_some((id, label, names))
            })
            .collect();
        if !importable.is_empty() {
            bar = bar.child(widgets::icon(IconName::Download, p.ink_muted, 13.)).child(muted(&p, "Found servers in"));
            for (id, label, names) in importable {
                let text = format!("{label} {}", names.len());
                bar = bar.child(widgets::button(
                    format!("conn_import_{id}"),
                    text,
                    BtnKind::Secondary,
                    &p,
                    false,
                    cx,
                    move |_this, _w, cx| {
                        let (id, label, names) = (id.clone(), label.clone(), names.clone());
                        with(|s| {
                            s.form = None;
                            s.import = Some(Import { source: id, label, picked: names, busy: false, error: None });
                        });
                        cx.notify();
                    },
                ));
            }
        }
        bar = bar.child(div().flex_1()).child(widgets::icon_button("conn_mcp_refresh", IconName::RefreshCw, &p, false, cx, |this, _w, cx| {
            fetch_servers(this.api.clone());
            fetch_discover(this.api.clone());
            cx.notify();
        }));
        if form.is_none() {
            bar = bar.child(widgets::button("conn_mcp_add", "Add server", BtnKind::Secondary, &p, false, cx, |this, w, cx| {
                this.mcp_open_form(None, w, cx);
                cx.notify();
            }));
        }
        card = card.child(bar);

        if let Some((kind, editing, fbusy, ferror, saved)) = form {
            card = card.child(divider(&p)).child(self.mcp_form(i, kind, editing, fbusy, ferror, saved, cx));
        }
        if let Some((source, label, picked, ibusy, ierror)) = import {
            card = card.child(divider(&p)).child(self.mcp_import_panel(&sources, &source, &label, &picked, ibusy, ierror, cx));
        }
        if let Some(e) = mcp_error {
            card = card.child(div().pb(px(12.)).child(error_line(&p, e)));
        }

        match (&servers, servers_error) {
            (_, Some(e)) => {
                card = card.child(divider(&p)).child(
                    div().flex().flex_col().gap(px(8.)).py(px(12.)).child(error_line(&p, e)).child(div().flex().child(
                        widgets::button("conn_mcp_retry", "Retry", BtnKind::Secondary, &p, false, cx, |this, _w, cx| {
                            fetch_servers(this.api.clone());
                            cx.notify();
                        }),
                    )),
                );
            }
            (None, None) => card = card.child(divider(&p)).child(muted(&p, "Loading…").py(px(14.))),
            (Some(list), None) if list.is_empty() => {
                card = card.child(divider(&p)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .py(px(14.))
                        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child("No custom servers yet"))
                        .child(muted(&p, "Paste a server's setup text from its help page, or bring over servers you use in other AI apps.")),
                );
            }
            (Some(list), None) => {
                for s in list {
                    card = card.child(divider(&p)).child(self.mcp_row(s, open.contains(&str_of(s, "name")), busy.contains(&str_of(s, "name")), cx));
                }
            }
        }

        group(
            &p,
            "Custom servers",
            Some("Some apps offer a way for AI assistants to connect to them (an MCP server). If an app's help page gives you one, add it here and zWork can use that app too."),
            card,
        )
    }

    fn mcp_row(&self, s: &Value, is_open: bool, is_busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let name = str_of(s, "name");
        let enabled = s.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let tools: Vec<Value> = s.get("tools").and_then(Value::as_array).cloned().unwrap_or_default();
        let (label, tone) = server_badge(s);
        let mut desc = str_of(s, "target");
        if !tools.is_empty() {
            desc = format!("{desc} · {} tool{}", tools.len(), if tools.len() == 1 { "" } else { "s" });
        }
        let n1 = name.clone();
        let n2 = name.clone();
        let right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(badge(&p, label, tone))
            .child(widgets::toggle(format!("conn_mcp_on_{name}"), enabled, &p, cx, move |this, on, _w, cx| {
                this.mcp_action(n1.clone(), move |api, n| Box::pin(async move { api.mcp_set_enabled(&n, on).await }));
                cx.notify();
            }))
            .child(widgets::icon_button(
                format!("conn_mcp_more_{name}"),
                if is_open { IconName::ChevronDown } else { IconName::ChevronRight },
                &p,
                is_open,
                cx,
                move |_this, _w, cx| {
                    let n = n2.clone();
                    with(|s| {
                        if s.open.contains(&n) {
                            s.open.retain(|x| x != &n);
                        } else {
                            s.open.push(n);
                        }
                    });
                    cx.notify();
                },
            ));
        let mut col = div().flex().flex_col().w_full().child(self.setting_row(&name, &desc, right.into_any_element()));

        let err = s.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()).map(str::to_string);
        if enabled && s.get("state").and_then(Value::as_str) == Some("error") {
            let n = name.clone();
            col = col.child(
                div().flex().flex_col().gap(px(8.)).pb(px(12.)).child(error_line(&p, err.clone().unwrap_or_else(|| "zWork couldn't start this server.".into()))).child(
                    div().flex().child(widgets::button(
                        format!("conn_mcp_retry_{name}"),
                        if is_busy { "Trying…" } else { "Try again" },
                        BtnKind::Secondary,
                        &p,
                        is_busy,
                        cx,
                        move |this, _w, cx| {
                            this.mcp_action(n.clone(), |api, n| Box::pin(async move { api.mcp_connect(&n).await }));
                            cx.notify();
                        },
                    )),
                ),
            );
        }
        if !is_open {
            return col.into_any_element();
        }

        let mut details = div().flex().flex_col().gap(px(10.)).pb(px(14.));
        let remote = s.get("transport").and_then(Value::as_str).is_some_and(|t| t != "stdio");
        let who = [str_of(s, "server_name"), str_of(s, "server_version")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
        let place = if remote { "remote" } else { "runs on this computer" };
        details = details.child(muted(&p, if who.is_empty() { place.to_string() } else { format!("{who} · {place}") }));
        if !tools.is_empty() {
            let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.));
            let mut any_writes = false;
            for t in &tools {
                let writes = !t.get("read_only").and_then(Value::as_bool).unwrap_or(false);
                any_writes |= writes;
                chips = chips.child(
                    div()
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(999.))
                        .border_1()
                        .border_color(if writes { alpha(p.warning, 0.4) } else { p.line })
                        .bg(if writes { alpha(p.warning, 0.08) } else { p.paper })
                        .text_size(px(11.5))
                        .text_color(p.ink_soft)
                        .child(str_of(t, "name")),
                );
            }
            details = details.child(chips);
            if any_writes {
                details = details.child(muted(&p, "zWork asks before running the highlighted tools, since they can make changes."));
            }
        }
        let config = s.get("config").cloned().unwrap_or(Value::Null);
        let (n3, n4, n5) = (name.clone(), name.clone(), name.clone());
        let mut buttons = div().flex().flex_row().flex_wrap().items_center().gap(px(8.));
        if enabled {
            buttons = buttons.child(widgets::button(
                format!("conn_mcp_reconnect_{name}"),
                if is_busy { "Connecting…" } else { "Reconnect" },
                BtnKind::Secondary,
                &p,
                is_busy,
                cx,
                move |this, _w, cx| {
                    this.mcp_action(n3.clone(), |api, n| Box::pin(async move { api.mcp_connect(&n).await }));
                    cx.notify();
                },
            ));
        }
        buttons = buttons
            .child(widgets::button(format!("conn_mcp_edit_{name}"), "Edit", BtnKind::Secondary, &p, false, cx, move |this, w, cx| {
                this.mcp_open_form(Some((n4.clone(), config.clone())), w, cx);
                cx.notify();
            }))
            .children(confirm_action_button(
                format!("conn_mcp_remove_{name}"),
                format!("conn_mcp_remove:{name}"),
                "Remove",
                "Yes, remove",
                &p,
                cx,
                move |this, _w, cx| {
                    let n = n5.clone();
                    with(|s| s.open.retain(|x| x != &n));
                    this.mcp_action(n, |api, n| Box::pin(async move { api.mcp_remove(&n).await }));
                    cx.notify();
                },
            ));
        details = details.child(buttons);
        if crate::ui::views::ui_expanded(&format!("conn_mcp_remove:{name}")) {
            details = details.child(muted(&p, format!("Remove {name}? zWork will stop using this server and forget its settings.")));
        }
        col.child(details).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn mcp_form(
        &self,
        i: &Inputs,
        kind: AddKind,
        editing: Option<String>,
        busy: bool,
        error: Option<String>,
        saved: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let title = match &editing {
            Some(n) => format!("Edit {n}"),
            None => "Add a connector".to_string(),
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .py(px(14.))
            .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(title));
        let set_kind = |_this: &mut Root, k: AddKind, _w: &mut Window, cx: &mut Context<Root>| {
            with(|s| {
                if let Some(f) = s.form.as_mut() {
                    f.kind = k;
                    f.error = None;
                }
            });
            cx.notify();
        };
        let options: &[(AddKind, &'static str, Option<usize>)] = if editing.is_some() {
            &[(AddKind::Program, "Program", None), (AddKind::Web, "Web address", None)]
        } else {
            &[(AddKind::Paste, "Paste setup", None), (AddKind::Program, "Program", None), (AddKind::Web, "Web address", None)]
        };
        col = col.child(div().flex().child(segmented("conn_mcp_kind", options, &kind, &p, cx, set_kind)));
        match kind {
            AddKind::Paste => {
                col = col.child(field_label(
                    &p,
                    "Setup text",
                    Some("Most instructions include a block of text for Claude, Cursor or VS Code. Paste it as is."),
                    widgets::textarea_box(&p, &i.paste, true),
                ));
            }
            AddKind::Program | AddKind::Web => {
                if editing.is_none() {
                    col = col.child(field_label(&p, "Name", None, widgets::input_box(&p, &i.name)));
                }
                if kind == AddKind::Program {
                    col = col
                        .child(field_label(&p, "Program to run", None, widgets::input_box(&p, &i.command)))
                        .child(field_label(&p, "Extra settings", Some("One name=value per line."), widgets::textarea_box(&p, &i.env, true)));
                } else {
                    col = col
                        .child(field_label(&p, "Web address", None, widgets::input_box(&p, &i.url)))
                        .child(field_label(&p, "Headers (optional)", Some("One Name: value per line."), widgets::textarea_box(&p, &i.headers, true)));
                }
            }
        }
        if let Some(e) = error {
            col = col.child(error_line(&p, e));
        }
        let mut buttons = div().flex().flex_row().justify_end().gap(px(8.));
        buttons = buttons.child(widgets::button("conn_mcp_cancel", if saved { "Close" } else { "Cancel" }, BtnKind::Ghost, &p, busy, cx, |_this, _w, cx| {
            with(|s| s.form = None);
            cx.notify();
        }));
        if saved {
            buttons = buttons.child(widgets::button("conn_mcp_done", "Done", BtnKind::Primary, &p, false, cx, |_this, _w, cx| {
                with(|s| s.form = None);
                cx.notify();
            }));
        } else {
            let label = if busy {
                "Connecting…"
            } else if editing.is_some() {
                "Save"
            } else {
                "Add"
            };
            buttons = buttons.child(widgets::button("conn_mcp_save", label, BtnKind::Primary, &p, busy, cx, |this, w, cx| {
                this.mcp_submit(w, cx);
                cx.notify();
            }));
        }
        col.child(buttons).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn mcp_import_panel(
        &self,
        sources: &[Value],
        source: &str,
        label: &str,
        picked: &[String],
        busy: bool,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .py(px(14.))
            .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(format!("Import from {label}")))
            .child(muted(&p, format!("These servers are set up in {label}. zWork copies their settings; {label} is not changed.")));
        let candidates = sources
            .iter()
            .find(|s| s.get("id").and_then(Value::as_str) == Some(source))
            .and_then(|s| s.get("servers").and_then(Value::as_array).cloned())
            .unwrap_or_default();
        for c in candidates.iter().filter(|x| !x.get("already_added").and_then(Value::as_bool).unwrap_or(false)) {
            let name = str_of(c, "name");
            let n = name.clone();
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(widgets::toggle(format!("conn_import_pick_{name}"), picked.contains(&name), &p, cx, move |_this, on, _w, cx| {
                        let n = n.clone();
                        with(|s| {
                            if let Some(imp) = s.import.as_mut() {
                                imp.picked.retain(|x| x != &n);
                                if on {
                                    imp.picked.push(n);
                                }
                            }
                        });
                        cx.notify();
                    }))
                    .child(div().text_size(px(13.)).text_color(p.ink).child(name.clone()))
                    .child(muted(&p, str_of(c, "target"))),
            );
        }
        if let Some(e) = error {
            col = col.child(error_line(&p, e));
        }
        let count = picked.len();
        let go = if busy { "Importing…".to_string() } else { format!("Import {count}") };
        col.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.))
                .child(widgets::button("conn_import_cancel", "Cancel", BtnKind::Ghost, &p, busy, cx, |_this, _w, cx| {
                    with(|s| s.import = None);
                    cx.notify();
                }))
                .child(widgets::button("conn_import_go", go, BtnKind::Primary, &p, busy || count == 0, cx, |this, _w, cx| {
                    this.mcp_import_submit();
                    cx.notify();
                })),
        )
        .into_any_element()
    }
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn ui_confirming(app: &str) -> bool {
    crate::ui::views::ui_expanded(&format!("conn_disconnect:{app}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    // `super::*` brings in gpui's `test` macro; use the standard one.
    use core::prelude::v1::test;
    use serde_json::json;

    #[test]
    fn error_text_reads_json_bodies() {
        let e = ApiError::Status { status: 400, body: r#"{"error":"Unknown app"}"#.into() };
        assert_eq!(error_text(&e), "Unknown app");
        let e = ApiError::Status { status: 502, body: String::new() };
        assert_eq!(error_text(&e), "Something went wrong (error 502). Try again.");
        let e = ApiError::Status { status: 500, body: "<html>oops</html>".into() };
        assert!(error_text(&e).starts_with("Something went wrong"));
        assert_eq!(error_text(&ApiError::Other("Nope".into())), "Nope");
    }

    #[test]
    fn checked_catches_soft_failures() {
        assert_eq!(checked(Ok(json!({"success": false, "error": "not found"}))), Err("not found".into()));
        assert!(checked(Ok(json!({"ok": false}))).is_err());
        assert!(checked(Ok(json!({"success": true}))).is_ok());
        assert!(checked(Ok(json!({"url": "https://x"}))).is_ok());
    }

    #[test]
    fn connect_errors_are_plain() {
        assert_eq!(friendly_connect_error("composio_auth_config_not_found"), "This app isn't ready to connect yet. Please try again later.");
        assert_eq!(friendly_connect_error("not signed in: sign in first"), "Sign in to zWork first, then connect your apps.");
        assert_eq!(
            friendly_connect_error("composio_unreachable"),
            "Couldn't reach zWork. Check your internet connection and try again."
        );
        assert_eq!(friendly_connect_error("Unknown app"), "Unknown app");
        assert_eq!(friendly_connect_error("weird_code"), "Something went wrong connecting this app. Please try again.");
        assert_eq!(friendly_connect_error(""), "Something went wrong connecting this app. Please try again.");
    }

    #[test]
    fn command_lines_round_trip() {
        let w = split_command_line(r#"npx -y "my server" 'a "b"' ''"#);
        assert_eq!(w, vec!["npx", "-y", "my server", "a \"b\"", ""]);
        assert_eq!(split_command_line(&join_command_line(&w)), w);
        assert!(split_command_line("   ").is_empty());
    }

    #[test]
    fn pairs() {
        let m = parse_pairs("API_KEY=abc=1\n=x\n  \nTOKEN = t ", '=');
        assert_eq!(m.get("API_KEY"), Some(&json!("abc=1")));
        assert_eq!(m.get("TOKEN"), Some(&json!("t")));
        assert_eq!(m.len(), 2);
        let h = parse_pairs("Authorization: Bearer x:y", ':');
        assert_eq!(h.get("Authorization"), Some(&json!("Bearer x:y")));
        assert_eq!(pairs_text(Some(&json!({"A": "1"})), "="), "A=1");
    }

    #[test]
    fn names() {
        let p = |c: &str| suggest_name(AddKind::Program, c, "");
        assert_eq!(p("npx -y @modelcontextprotocol/server-filesystem ~/Documents"), "filesystem");
        assert_eq!(p("uvx mcp-server-fetch"), "fetch");
        assert_eq!(p("npx -y @upstash/context7-mcp@latest"), "context7");
        assert_eq!(p("/usr/local/bin/my_tool --flag"), "my_tool");
        assert_eq!(p(""), "");
        assert_eq!(suggest_name(AddKind::Web, "", "https://mcp.notion.com/mcp"), "notion");
        assert_eq!(suggest_name(AddKind::Web, "", "not a url"), "");
        assert_eq!(sanitize_name("My Server!"), "My-Server-");
    }

    #[test]
    fn edit_keeps_hidden_settings() {
        let old = json!({"command": "npx", "args": ["a"], "env": {"K": "v"}, "cwd": "/tmp", "enabled": false, "timeout_ms": 5000});
        let new = json!({"command": "uvx", "args": ["b"], "env": {}});
        let m = merge_config(&old, new);
        assert_eq!(m, json!({"command": "uvx", "args": ["b"], "cwd": "/tmp", "enabled": false, "timeout_ms": 5000}));
        // switching to a web address drops the program's keys
        let m = merge_config(&old, json!({"url": "https://x", "headers": {"A": "b"}}));
        assert_eq!(m, json!({"url": "https://x", "headers": {"A": "b"}, "enabled": false, "timeout_ms": 5000}));
        let sse = json!({"type": "sse", "url": "https://old"});
        assert_eq!(merge_config(&sse, json!({"url": "https://new", "headers": {}})), json!({"type": "sse", "url": "https://new"}));
    }

    #[test]
    fn accounts_dedupe() {
        let v = json!({"accounts": [
            {"app": "slack", "status": "EXPIRED", "app_name": "Slack"},
            {"app": "slack", "status": "ACTIVE", "app_name": "Slack"},
            {"app": "gmail", "status": "INITIATED"},
            {"app": "Asana", "status": "FAILED"},
        ]});
        let a = accounts_from(&v);
        assert_eq!(
            a,
            vec![
                Account { app: "asana".into(), name: "asana".into(), active: false },
                Account { app: "slack".into(), name: "Slack".into(), active: true },
            ]
        );
    }

    #[test]
    fn catalog_and_search() {
        let v = json!({"toolkits": [
            {"slug": "gmail", "name": "Gmail", "description": "Email. More.", "categories": ["email"], "auth": ["OAUTH2"]},
            {"slug": "xero", "name": "Xero", "description": "", "categories": ["accounting"], "auth": ["API_KEY"]},
            {"slug": "", "name": "Broken"},
        ]});
        let all = toolkits_from(&v);
        assert_eq!(all.len(), 2);
        assert!(all[0].oauth && !all[1].oauth);
        assert_eq!(blurb(&all[0]), "Email.");
        assert_eq!(blurb(&all[1]), "Use Xero from zWork");
        let (pop, more) = visible_toolkits(&all, "");
        assert_eq!(pop.iter().map(|t| t.slug.as_str()).collect::<Vec<_>>(), vec!["gmail", "xero"]);
        assert!(!more);
        assert_eq!(visible_toolkits(&all, "ACCOUNT").0[0].slug, "xero");
        assert!(visible_toolkits(&all, "zzz").0.is_empty());
        let apps = toolkits_from(&json!({"apps": [{"id": "slack", "name": "Slack"}]}));
        assert_eq!(apps[0].slug, "slack");
    }

    #[test]
    fn settling() {
        assert!(servers_settling(&[json!({"state": "connecting"})]));
        assert!(servers_settling(&[json!({"state": "idle", "enabled": true})]));
        assert!(!servers_settling(&[json!({"state": "idle", "enabled": false}), json!({"state": "connected"})]));
        assert_eq!(server_badge(&json!({"state": "error", "enabled": true})).0, "Can't connect");
        assert_eq!(server_badge(&json!({"state": "connected", "enabled": false})).0, "Off");
    }
}
