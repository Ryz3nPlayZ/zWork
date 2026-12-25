//! What a chat from the Chrome side panel may touch without asking. The panel
//! belongs to one tab (its "home"): zWork reads, clicks and types there
//! freely, and in any tab the user added as context. Searching the web,
//! opening a tab, leaving the home page for another site, or using any other
//! tab asks first, with the same OK card every risky step uses. A yes sticks
//! for the rest of the chat. Chats from the desktop app have no scope, so
//! nothing here changes them.

use crate::tools::Risk;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

#[derive(Deserialize, Clone, Debug, Default)]
pub struct ScopeTab {
    pub id: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
}

/// Sent by the side panel with every message.
#[derive(Deserialize, Clone, Debug)]
pub struct ScopeRequest {
    pub home: ScopeTab,
    #[serde(default)]
    pub context: Vec<ScopeTab>,
}

#[derive(Default)]
struct Scope {
    home: u32,
    home_host: String,
    /// Tab id → title, for every tab zWork may use (home, context, approved).
    tabs: HashMap<u32, String>,
    /// Hosts the user OK'd the home tab moving to.
    hosts: HashSet<String>,
    web_ok: bool,
    new_tabs_ok: bool,
}

static SCOPES: Mutex<Option<HashMap<String, Scope>>> = Mutex::new(None);

fn with<R>(chat_id: &str, f: impl FnOnce(Option<&mut Scope>) -> R) -> R {
    let mut g = SCOPES.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new).get_mut(chat_id))
}

pub fn host(url: &str) -> String {
    url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").to_lowercase()
}

/// Refresh a chat's scope from the panel's latest message. Past approvals stay.
pub fn set(chat_id: &str, req: &ScopeRequest) {
    let mut g = SCOPES.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(HashMap::new).entry(chat_id.to_string()).or_default();
    s.home = req.home.id;
    s.home_host = host(&req.home.url);
    for t in std::iter::once(&req.home).chain(&req.context) {
        s.tabs.insert(t.id, t.title.clone());
    }
}

/// The note the model gets about which tabs it may use.
pub fn describe(req: &ScopeRequest) -> String {
    let mut out = format!(
        "## Working in Chrome\nThis chat sits next to the tab \"{}\" ({}), tab_id {}. The browser tools act on it when you leave out tab_id.",
        clip(&req.home.title, 80),
        clip(&req.home.url, 160),
        req.home.id
    );
    if !req.context.is_empty() {
        out.push_str("\nThe user also added these tabs for you to read and use (pass their tab_id):");
        for t in req.context.iter().take(12) {
            out.push_str(&format!("\n- tab_id {}: \"{}\" ({})", t.id, clip(&t.title, 80), clip(&t.url, 120)));
        }
    }
    out.push_str("\nAnything else (searching the web, opening a new tab, going to another site, or using another tab) asks the user first, so only do it when the task needs it.");
    out
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

const BROWSER_PAGE_TOOLS: &[&str] =
    &["browser_snapshot", "browser_click", "browser_type", "browser_scroll", "browser_eval", "browser_screenshot"];
const WEB_TOOLS: &[&str] = &["web_search", "search_papers"];

/// Before a tool runs in a panel chat: fill in the home tab where the call
/// names none, and say whether it needs the user's OK. `None` = no scope here.
pub fn check(chat_id: &str, tool: &str, params: &mut Value) -> Option<Risk> {
    with(chat_id, |s| {
        let s = s?;
        let page_tool = BROWSER_PAGE_TOOLS.contains(&tool);
        if page_tool || tool == "browser_navigate" {
            let given = params.get("tab_id").and_then(|v| v.as_u64()).map(|v| v as u32);
            if given.is_none() && !params.get("new_tab").and_then(|v| v.as_bool()).unwrap_or(false) {
                params["tab_id"] = json!(s.home);
            }
        }
        let tab = params.get("tab_id").and_then(|v| v.as_u64()).map(|v| v as u32);
        let ask = |reason: String| Some(Risk::Destructive { reason });
        if page_tool {
            let id = tab.unwrap_or(s.home);
            return if s.tabs.contains_key(&id) { Some(Risk::Safe) } else { ask(format!("Use another tab (tab {id}), one you didn't add to this chat")) };
        }
        match tool {
            "browser_navigate" => {
                let url = params.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let h = host(url);
                if params.get("new_tab").and_then(|v| v.as_bool()).unwrap_or(false) {
                    return if s.new_tabs_ok { Some(Risk::Safe) } else { ask(format!("Open a new tab: {}", clip(url, 120))) };
                }
                let id = tab.unwrap_or(s.home);
                if !s.tabs.contains_key(&id) {
                    return ask(format!("Go to {} in another tab (tab {id})", clip(url, 120)));
                }
                if id == s.home && h != s.home_host && !s.hosts.contains(&h) {
                    return ask(format!("Leave this page and go to {h}"));
                }
                Some(Risk::Safe)
            }
            t if WEB_TOOLS.contains(&t) => {
                if s.web_ok {
                    return Some(Risk::Safe);
                }
                let q = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
                ask(format!("Search the web for \"{}\"", clip(q, 100)))
            }
            _ => None,
        }
    })
}

/// The user said yes: remember it for the rest of the chat.
pub fn grant(chat_id: &str, tool: &str, params: &Value) {
    with(chat_id, |s| {
        let Some(s) = s else { return };
        let tab = params.get("tab_id").and_then(|v| v.as_u64()).map(|v| v as u32);
        match tool {
            t if WEB_TOOLS.contains(&t) => s.web_ok = true,
            "browser_navigate" if params.get("new_tab").and_then(|v| v.as_bool()).unwrap_or(false) => s.new_tabs_ok = true,
            "browser_navigate" => {
                let h = host(params.get("url").and_then(|v| v.as_str()).unwrap_or(""));
                match tab {
                    Some(id) if id != s.home => {
                        s.tabs.entry(id).or_default();
                    }
                    _ => {
                        s.hosts.insert(h);
                    }
                }
            }
            _ => {
                if let Some(id) = tab {
                    s.tabs.entry(id).or_default();
                }
            }
        }
    })
}

/// Whether this chat came from the Chrome side panel.
pub fn has(chat_id: &str) -> bool {
    with(chat_id, |s| s.is_some())
}

/// A tab zWork opened itself is one it may keep using.
pub fn add_tab(chat_id: &str, id: u32, title: &str) {
    with(chat_id, |s| {
        if let Some(s) = s {
            s.tabs.insert(id, title.to_string());
        }
    })
}

/// browser_tabs in a panel chat: mark which tabs zWork may use freely.
pub fn label_tabs(chat_id: &str, raw: String) -> String {
    with(chat_id, |s| {
        let Some(s) = s else { return raw };
        // The bridge answers {id, ok, result: [tabs]}.
        let Some(tabs) = serde_json::from_str::<Value>(&raw).ok().and_then(|v| v.get("result").and_then(|r| r.as_array()).cloned()) else {
            return raw;
        };
        let list: Vec<Value> = tabs
            .iter()
            .map(|t| {
                let id = t.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                json!({
                    "tab_id": id,
                    "title": t.get("title"),
                    "url": t.get("url"),
                    "active": t.get("active"),
                    "in_this_chat": s.tabs.contains_key(&id),
                    "home": id == s.home,
                })
            })
            .collect();
        format!(
            "{}\n(Tabs with in_this_chat=false ask the user before you read or use them.)",
            serde_json::to_string(&list).unwrap_or(raw)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scoped(chat: &str) {
        set(
            chat,
            &ScopeRequest {
                home: ScopeTab { id: 1, title: "Home".into(), url: "https://a.com/x".into() },
                context: vec![ScopeTab { id: 2, title: "Ctx".into(), url: "https://b.com".into() }],
            },
        );
    }
    fn asks(r: Option<Risk>) -> bool {
        matches!(r, Some(Risk::Destructive { .. }))
    }

    #[test]
    fn home_and_context_tabs_are_free_others_ask() {
        scoped("c1");
        let mut p = json!({});
        assert!(!asks(check("c1", "browser_snapshot", &mut p)));
        assert_eq!(p["tab_id"], 1);
        assert!(!asks(check("c1", "browser_click", &mut json!({"tab_id": 2}))));
        let mut other = json!({"tab_id": 9});
        assert!(asks(check("c1", "browser_snapshot", &mut other)));
        grant("c1", "browser_snapshot", &other);
        assert!(!asks(check("c1", "browser_snapshot", &mut other)));
    }

    #[test]
    fn web_new_tabs_and_other_sites_ask_once() {
        scoped("c2");
        let mut q = json!({"query": "x"});
        assert!(asks(check("c2", "web_search", &mut q)));
        grant("c2", "web_search", &q);
        assert!(!asks(check("c2", "web_search", &mut q)));
        let mut nt = json!({"url": "https://c.com", "new_tab": true});
        assert!(asks(check("c2", "browser_navigate", &mut nt)));
        assert!(!asks(check("c2", "browser_navigate", &mut json!({"url": "https://a.com/y"}))));
        let mut away = json!({"url": "https://evil.com"});
        assert!(asks(check("c2", "browser_navigate", &mut away)));
        grant("c2", "browser_navigate", &away);
        assert!(!asks(check("c2", "browser_navigate", &mut json!({"url": "https://evil.com/2"}))));
    }

    #[test]
    fn desktop_chats_have_no_scope() {
        assert!(check("no-such-chat", "web_search", &mut json!({})).is_none());
    }
}
