//! Settings -> Skills: what zWork knows how to do, and the skills.sh store.
//! Mirrors the React `SkillsPage`: your skills, a pack, store categories and
//! search, the skills that ship with zWork, ones from other AI apps, and a
//! store skill's page (add, update, remove, what it tells zWork).
//!
//! State lives here, like `connectors.rs`: the page polls while it is open
//! (search pause, pack progress) and stops when you leave it.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::connectors::{error_line, muted};
use super::*;
use crate::api::ApiError;
use crate::runtime::runtime;

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

/// Skills that ship with zWork, in display order: (name, title, blurb).
const INCLUDED: [(&str, &str, &str); 11] = [
    ("pdf", "PDF files", "Read, fill in, merge and split PDFs."),
    ("docx", "Word documents", "Write and edit Word documents, tracked changes included."),
    ("xlsx", "Spreadsheets", "Build and fix Excel sheets with formulas and charts."),
    ("pptx", "Slide decks", "Make and edit PowerPoint presentations."),
    ("doc-coauthoring", "Writing documents together", "Plan and draft longer documents with you, section by section."),
    ("internal-comms", "Team updates", "Status reports, newsletters and announcements for your team."),
    ("academic-research", "Academic research", "Find papers and help with literature reviews and citations."),
    ("theme-factory", "Document themes", "Give slides, documents and reports one consistent look."),
    ("canvas-design", "Posters and visuals", "Design posters and simple visuals as images or PDFs."),
    ("computer-use", "Apps on your Mac", "Work in apps like Notes, Mail and Finder for you."),
    ("zbctl-browser", "Your web browser", "Work in your own Chrome, on sites you're signed in to."),
];

const SMALL_BUSINESS: &str = "small-business";

/// "meeting-notes" -> "Meeting notes" (a leading `prefix:` is dropped).
pub(crate) fn humanize(name: &str) -> String {
    let name = match name.split_once(':') {
        Some((pre, rest)) if !pre.is_empty() && pre.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) => rest,
        _ => name,
    };
    let text = name.split(['-', '_']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn pack_title(name: &str) -> String {
    if name == "ap-processor" {
        "Accounts payable".into()
    } else {
        humanize(name)
    }
}

fn other_app(source: &str) -> String {
    match source {
        "project" => "This folder".into(),
        "claude" => "From Claude".into(),
        "codex" => "From Codex".into(),
        "agents" => "From other AI apps".into(),
        "pi" => "From Pi".into(),
        "opencode" => "From OpenCode".into(),
        other => format!("From {other}"),
    }
}

fn scan_flag_text(flag: &str) -> Option<&'static str> {
    match flag {
        "online" => Some("can go online"),
        "secrets" => Some("can read saved passwords and keys"),
        "ai_settings" => Some("can change the settings of zWork or other AI apps"),
        "startup" => Some("can set themselves to start on their own"),
        _ => None,
    }
}

fn plural(n: u64, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// React's `friendlyStoreError`: the backend's `"error":"code"` as a sentence.
pub(crate) fn friendly_store_error(raw: &str, name: Option<&str>) -> String {
    let code: String = raw
        .split_once("\"error\":\"")
        .map(|(_, rest)| rest.chars().take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_').collect())
        .unwrap_or_default();
    match code.as_str() {
        "skill_name_taken" => format!("You already have a skill called {}, so this one wasn't added.", name.unwrap_or("this")),
        "skills_unreachable" => "Couldn't reach skills.sh. Check your internet connection and try again.".into(),
        "skill_not_found" => "This skill isn't on skills.sh any more.".into(),
        "skill_too_large" => "This skill is too big to add.".into(),
        c if c.starts_with("skill_md") || c == "skill_files_invalid" || c == "skill_name_invalid" => {
            "This skill isn't set up in a way zWork can use.".into()
        }
        "skill_write_failed" => "Couldn't save the skill on this computer. Try again.".into(),
        "skill_pack_running" => "The pack is already being added. Give it a moment.".into(),
        "skill_not_removable" => "zWork didn't add this skill, so it can't remove it.".into(),
        _ => "Something went wrong. Try again.".into(),
    }
}

fn store_error(e: &ApiError, name: Option<&str>) -> String {
    match e {
        ApiError::Network(_) => friendly_store_error("\"error\":\"skills_unreachable\"", name),
        ApiError::Status { body, .. } => friendly_store_error(body, name),
        ApiError::Other(s) => friendly_store_error(s, name),
    }
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn list_of(v: &Value, k: &str) -> Vec<Value> {
    v.get(k).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// The installed list split the way the page shows it:
/// (added by you, added from the pack, included, behind the scenes, from other apps).
type Split = (Vec<Value>, Vec<Value>, Vec<Value>, usize, Vec<Value>);

pub(crate) fn split_installed(installed: &[Value], pack_ids: &[String]) -> Split {
    let src = |v: &Value| str_of(v, "source");
    let from_pack = |v: &Value| src(v) == "user" && pack_ids.iter().any(|id| !id.is_empty() && *id == str_of(v, "store_id"));
    let added = installed.iter().filter(|v| src(v) == "user" && !from_pack(v)).cloned().collect();
    let pack_added = installed.iter().filter(|v| from_pack(v)).cloned().collect();
    let included = INCLUDED
        .iter()
        .filter_map(|(n, _, _)| installed.iter().find(|v| src(v) == "bundled" && str_of(v, "name") == *n).cloned())
        .collect();
    let behind = installed
        .iter()
        .filter(|v| src(v) == "bundled" && !INCLUDED.iter().any(|(n, _, _)| *n == str_of(v, "name")))
        .count();
    let others = installed.iter().filter(|v| src(v) != "user" && src(v) != "bundled").cloned().collect();
    (added, pack_added, included, behind, others)
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Default)]
struct State {
    installed: Option<Vec<Value>>,
    installed_error: Option<String>,
    categories: Vec<(String, String)>,
    pack: Option<Value>,
    category: String,
    /// Browse results per category (kept while the app runs).
    browse: HashMap<String, Value>,
    /// The search box as last seen by the poll, and the query searched.
    seen: String,
    query: String,
    results: Option<(String, Result<Vec<Value>, String>)>,
    /// The store skill whose page is open, and its details.
    open: Option<Value>,
    detail: Option<(String, Result<Value, String>)>,
    /// A request in flight (skill id or name, or "pack").
    busy: Option<String>,
    error: Option<String>,
    pack_running: bool,
    pack_progress: Option<(u64, u64)>,
    pack_last: Option<Value>,
    show_others: bool,
    dirty: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut g);
    g.dirty = true;
    r
}

fn read<R>(f: impl FnOnce(&State) -> R) -> R {
    f(&STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

fn fetch_installed(api: crate::api::Api) {
    runtime().spawn(async move {
        let r = api.get("/api/skills").await;
        with(|s| match r {
            Ok(v) => {
                s.installed = Some(list_of(&v, "skills"));
                s.installed_error = None;
            }
            Err(e) => s.installed_error = Some(super::connectors::error_text(&e)),
        });
    });
}

fn fetch_shelf(api: crate::api::Api) {
    runtime().spawn(async move {
        if let Ok(v) = api.get("/api/skills/store/shelf").await {
            with(|s| {
                s.categories = list_of(&v, "categories").iter().map(|c| (str_of(c, "key"), str_of(c, "title"))).collect();
                s.pack = v.get("pack").filter(|p| p.is_object()).cloned();
            });
        }
    });
}

fn fetch_browse(api: crate::api::Api, key: String) {
    runtime().spawn(async move {
        let r = api.get(&format!("/api/skills/store/browse?category={}", crate::api::urlencode(&key))).await;
        let v = r.unwrap_or_else(|_| json!({ "skills": [], "more": [], "offline": true }));
        with(|s| {
            s.browse.insert(key, v);
        });
    });
}

fn fetch_search(api: crate::api::Api, q: String) {
    runtime().spawn(async move {
        let r = api.get(&format!("/api/skills/store/search?q={}", crate::api::urlencode(&q))).await;
        with(|s| s.results = Some((q, r.map(|v| list_of(&v, "skills")).map_err(|e| store_error(&e, None)))));
    });
}

fn fetch_detail(api: crate::api::Api, id: String) {
    runtime().spawn(async move {
        let r = api.get(&format!("/api/skills/store/detail?id={}", crate::api::urlencode(&id))).await;
        with(|s| s.detail = Some((id, r.map_err(|e| store_error(&e, None)))));
    });
}

fn fetch_progress(api: crate::api::Api) {
    runtime().spawn(async move {
        let Ok(p) = api.get("/api/skills/store/pack/progress").await else { return };
        let num = |k: &str| p.get(k).and_then(Value::as_u64).unwrap_or(0);
        let running = p.get("running").and_then(Value::as_bool) == Some(true);
        let last = p.get("last").cloned().filter(|l| !l.is_null());
        // Our own install request clears `pack_running` when it returns; one
        // found running on open (the page was reopened mid-install) ends here.
        let ended = with(|s| {
            s.pack_progress = Some((num("done"), num("total")));
            if running {
                s.pack_running = true;
                return false;
            }
            let ours = s.busy.as_deref() == Some("pack");
            let ended = s.pack_running && !ours;
            if !ours {
                s.pack_running = false;
                if s.pack_last.is_none() || ended {
                    s.pack_last = last;
                }
            }
            ended
        });
        if ended {
            fetch_installed(api);
        }
    });
}

thread_local! {
    static SEARCH: RefCell<Option<Entity<InputState>>> = const { RefCell::new(None) };
}

fn search_input(window: &mut Window, cx: &mut Context<Root>) -> Entity<InputState> {
    if let Some(e) = SEARCH.with(|s| s.borrow().clone()) {
        return e;
    }
    let e = cx.new(|cx| InputState::new(window, cx).placeholder("Search thousands of skills on skills.sh"));
    cx.observe(&e, |_this, _e, cx| cx.notify()).detach();
    SEARCH.with(|s| *s.borrow_mut() = Some(e.clone()));
    e
}

impl Root {
    /// Load everything and keep the page fresh while it is open.
    pub(crate) fn skills_open(&mut self, cx: &mut Context<Self>) {
        fetch_installed(self.api.clone());
        fetch_progress(self.api.clone());
        let (need_shelf, cat, need_browse) = with(|s| {
            if s.category.is_empty() {
                s.category = "popular".into();
            }
            (s.categories.is_empty(), s.category.clone(), !s.browse.contains_key(&s.category))
        });
        if need_shelf {
            fetch_shelf(self.api.clone());
        }
        if need_browse {
            fetch_browse(self.api.clone(), cat);
        }
        if self.skills_poll.is_some() {
            return;
        }
        self.skills_poll = Some(cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let alive = this
                .update(cx, |root, cx| {
                    if root.view != View::Settings || root.settings_tab != SettingsTab::Skills {
                        root.skills_poll = None;
                        return false;
                    }
                    let q = SEARCH
                        .with(|s| s.borrow().as_ref().map(|e| e.read(cx).value().trim().to_string()))
                        .unwrap_or_default();
                    let (search, running) = {
                        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                        let mut search = None;
                        // Search once the box has stayed the same for one tick.
                        if q != g.query && q == g.seen {
                            g.query = q.clone();
                            g.dirty = true;
                            if q.chars().count() >= 2 {
                                search = Some(q);
                            }
                        } else {
                            g.seen = q;
                        }
                        (search, g.pack_running)
                    };
                    if let Some(q) = search {
                        fetch_search(root.api.clone(), q);
                    }
                    if running {
                        fetch_progress(root.api.clone());
                    }
                    if std::mem::take(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()).dirty) {
                        cx.notify();
                    }
                    true
                })
                .unwrap_or(false);
            if !alive {
                return;
            }
        }));
    }

    fn skill_install(&mut self, id: String, title: String) {
        let api = self.api.clone();
        with(|s| {
            s.busy = Some(id.clone());
            s.error = None;
        });
        runtime().spawn(async move {
            let r = api.post("/api/skills/store/install", json!({ "id": id })).await;
            with(|s| {
                s.busy = None;
                if let Err(e) = &r {
                    s.error = Some(store_error(e, Some(&title)));
                }
            });
            refresh_after_change(api, Some(id));
        });
    }

    fn skill_remove(&mut self, name: String) {
        let api = self.api.clone();
        let open_id = read(|s| s.open.as_ref().map(|o| str_of(o, "id")));
        with(|s| {
            s.busy = Some(name.clone());
            s.error = None;
        });
        runtime().spawn(async move {
            let r = api.post("/api/skills/store/remove", json!({ "name": name })).await;
            with(|s| {
                s.busy = None;
                if let Err(e) = &r {
                    s.error = Some(store_error(e, None));
                }
            });
            refresh_after_change(api, open_id);
        });
    }

    fn skill_pack_install(&mut self) {
        let api = self.api.clone();
        with(|s| {
            s.busy = Some("pack".into());
            s.pack_running = true;
            s.pack_progress = None;
            s.pack_last = None;
            s.error = None;
        });
        runtime().spawn(async move {
            let r = api.post("/api/skills/store/pack/install", json!({})).await;
            with(|s| {
                s.busy = None;
                s.pack_running = false;
                match r {
                    Ok(v) => s.pack_last = Some(v),
                    Err(e) => s.error = Some(store_error(&e, None)),
                }
            });
            refresh_after_change(api, None);
        });
    }

    fn skill_pack_remove(&mut self, names: Vec<String>) {
        let api = self.api.clone();
        with(|s| {
            s.busy = Some("pack".into());
            s.pack_last = None;
            s.error = None;
        });
        runtime().spawn(async move {
            for name in names {
                if let Err(e) = api.post("/api/skills/store/remove", json!({ "name": name })).await {
                    with(|s| s.error = Some(store_error(&e, None)));
                    break;
                }
            }
            with(|s| s.busy = None);
            refresh_after_change(api, None);
        });
    }

    fn skill_open_store(&mut self, v: Value) {
        let id = str_of(&v, "id");
        with(|s| {
            s.open = Some(v);
            s.detail = None;
            s.error = None;
        });
        fetch_detail(self.api.clone(), id);
    }

    pub(super) fn settings_skills(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(open) = read(|s| s.open.clone()) {
            return self.skill_detail(open, cx);
        }
        let p = self.palette;
        let search = search_input(window, cx);
        let q = search.read(cx).value().trim().to_string();
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let installed = g.installed.clone();
        let installed_error = g.installed_error.clone();
        let categories = g.categories.clone();
        let pack = g.pack.clone();
        let category = g.category.clone();
        let browse = g.browse.get(&category).cloned();
        let results = g.results.clone().filter(|(rq, _)| *rq == q);
        let busy = g.busy.clone();
        let error = g.error.clone();
        let show_others = g.show_others;
        drop(g);

        let mut col = div().flex().flex_col().gap(px(28.)).w_full().child(panel_header(
            &p,
            "Skills",
            "Skills teach zWork how to do a kind of task your way, like proofreading an essay, planning a trip or tidying a budget.",
        ));

        // Search + categories
        let mut top = div().flex().flex_col().gap(px(12.)).w_full().child(widgets::input_box(&p, &search));
        if q.chars().count() < 2 && !categories.is_empty() {
            let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.));
            for (key, title) in categories {
                let kind = if key == category { BtnKind::Primary } else { BtnKind::Secondary };
                let k = key.clone();
                chips = chips.child(widgets::button(format!("skill_cat_{key}"), title, kind, &p, false, cx, move |this, _w, cx| {
                    let need = with(|s| {
                        s.category = k.clone();
                        !s.browse.contains_key(&k)
                    });
                    if need {
                        fetch_browse(this.api.clone(), k.clone());
                    }
                    cx.notify();
                }));
            }
            top = top.child(chips);
        }
        col = col.child(top);
        if let Some(e) = error {
            col = col.child(error_line(&p, e));
        }
        if let Some(e) = installed_error {
            col = col.child(error_line(&p, e));
        }
        let Some(installed) = installed else {
            return col.child(muted(&p, "Loading skills…")).into_any_element();
        };
        let busy_any = busy.is_some();
        let pack_ids: Vec<String> = pack.as_ref().map(|pk| list_of(pk, "skills").iter().map(|s| str_of(s, "id")).collect()).unwrap_or_default();
        let (added, pack_added, included, behind, others) = split_installed(&installed, &pack_ids);
        let is_installed = |id: &str| installed.iter().any(|v| !id.is_empty() && str_of(v, "store_id") == id);

        // Searching: what's already here, then the store.
        if q.chars().count() >= 2 {
            let ql = q.to_lowercase();
            let local: Vec<&Value> = installed
                .iter()
                .filter(|v| str_of(v, "name").to_lowercase().contains(&ql) || str_of(v, "description").to_lowercase().contains(&ql))
                .collect();
            if !local.is_empty() {
                let mut card = settings_card(&p);
                for (n, v) in local.iter().enumerate() {
                    if n > 0 {
                        card = card.child(divider(&p));
                    }
                    card = card.child(self.skill_row(&str_of(v, "name"), humanize(&str_of(v, "name")), str_of(v, "description"), None, badge(&p, "Added", Tone::Success), cx));
                }
                col = col.child(group(&p, "Already in zWork", None, card));
            }
            let mut card = settings_card(&p);
            match results {
                None => card = card.child(muted(&p, "Searching skills.sh…").py(px(14.))),
                Some((_, Err(e))) => card = card.child(div().py(px(12.)).child(error_line(&p, e))),
                Some((_, Ok(list))) if list.is_empty() && local.is_empty() => {
                    card = card.child(muted(&p, format!("No skills match “{q}”. Try a word for the task, like invoices or essays.")).py(px(14.)));
                }
                Some((_, Ok(list))) => {
                    if list.is_empty() {
                        card = card.child(muted(&p, "Nothing more on skills.sh.").py(px(14.)));
                    }
                    for (n, v) in list.iter().enumerate() {
                        if n > 0 {
                            card = card.child(divider(&p));
                        }
                        card = card.child(self.store_row(v, is_installed(&str_of(v, "id")), busy.as_deref(), busy_any, cx));
                    }
                }
            }
            return col.child(group(&p, "On skills.sh", None, card)).into_any_element();
        }

        // Added by you
        if !added.is_empty() {
            let mut card = settings_card(&p);
            for (n, v) in added.iter().enumerate() {
                if n > 0 {
                    card = card.child(divider(&p));
                }
                let name = str_of(v, "name");
                let store_id = str_of(v, "store_id");
                let removable = !store_id.is_empty() || v.get("saved").and_then(Value::as_bool) == Some(true);
                let control = if busy.as_deref() == Some(name.as_str()) {
                    muted(&p, "Removing…").into_any_element()
                } else if removable {
                    let nm = name.clone();
                    let mut d = div().flex().flex_row().items_center().gap(px(8.));
                    d = d.child(ask_button(format!("skill_remove_{name}"), "Remove", Confirm {
                        title: format!("Remove {}?", quoted(&humanize(&name))).into(),
                        body: if store_id.is_empty() { "zWork stops using this skill and forgets its steps. You can save it again from a chat." } else { "zWork stops using this skill. You can add it again from the store any time." }.into(),
                        keep: "Keep skill".into(),
                        confirm: "Remove skill".into(),
                        action: act(move |this, _, cx| {
                            this.skill_remove(nm.clone());
                            cx.notify();
                        }),
                    }, &p, cx));
                    d.into_any_element()
                } else {
                    muted(&p, "In your skills folder").into_any_element()
                };
                let desc = str_of(v, "description");
                let open = (!store_id.is_empty()).then(|| json!({ "id": store_id, "name": name, "source": store_id.split('/').take(2).collect::<Vec<_>>().join("/") }));
                card = card.child(self.skill_row(&name, humanize(&name), desc, open, control, cx));
            }
            col = col.child(group(&p, "Added by you", None, card));
        }

        // The pack
        if let Some(pk) = &pack {
            if !pack_added.is_empty() || category == SMALL_BUSINESS {
                col = col.child(self.skill_pack(pk, &pack_added, cx));
            }
        }

        // The chosen category
        let mut card = settings_card(&p);
        let mut more: Vec<Value> = Vec::new();
        let mut offline = false;
        match &browse {
            None => card = card.child(muted(&p, "Loading skills…").py(px(14.))),
            Some(b) => {
                offline = b.get("offline").and_then(Value::as_bool) == Some(true);
                more = list_of(b, "more");
                let list = list_of(b, "skills");
                if list.is_empty() {
                    card = card.child(muted(&p, "Nothing here right now.").py(px(14.)));
                }
                for (n, v) in list.iter().enumerate() {
                    if n > 0 {
                        card = card.child(divider(&p));
                    }
                    card = card.child(self.store_row(v, is_installed(&str_of(v, "id")), busy.as_deref(), busy_any, cx));
                }
            }
        }
        let hint = offline.then_some("Couldn't reach skills.sh, so install counts and more skills aren't showing. You can still open these to read them.");
        col = col.child(group(&p, "From skills.sh", hint, card));
        if !more.is_empty() {
            let mut card = settings_card(&p);
            for (n, v) in more.iter().enumerate() {
                if n > 0 {
                    card = card.child(divider(&p));
                }
                card = card.child(self.store_row(v, is_installed(&str_of(v, "id")), busy.as_deref(), busy_any, cx));
            }
            col = col.child(group(&p, "More on skills.sh", None, card));
        }

        // Included with zWork
        if !included.is_empty() {
            let mut card = settings_card(&p);
            for (n, v) in included.iter().enumerate() {
                if n > 0 {
                    card = card.child(divider(&p));
                }
                let name = str_of(v, "name");
                let (_, title, blurb) = INCLUDED.iter().find(|(n, _, _)| *n == name).copied().unwrap_or_default();
                card = card.child(self.setting_row(title, blurb, div().into_any_element()));
            }
            let hint = (behind > 0).then(|| format!("zWork also has {} it uses behind the scenes.", plural(behind as u64, "more skill")));
            col = col.child(group(&p, "Included with zWork", hint.as_deref(), card));
        }

        // From other apps
        if !others.is_empty() {
            let mut card = settings_card(&p).child(
                self.setting_row(
                    &format!("{} from other apps on this computer", plural(others.len() as u64, "skill")),
                    "zWork can also use skills you set up for other AI apps. Manage them in those apps.",
                    widgets::button("skills_others_toggle", if show_others { "Hide" } else { "Show" }, BtnKind::Secondary, &p, false, cx, |_this, _w, cx| {
                        with(|s| s.show_others = !s.show_others);
                        cx.notify();
                    }),
                ),
            );
            if show_others {
                for v in &others {
                    let name = str_of(v, "name");
                    card = card.child(divider(&p)).child(self.setting_row(
                        &humanize(&name),
                        &str_of(v, "description"),
                        muted(&p, other_app(&str_of(v, "source"))).into_any_element(),
                    ));
                }
            }
            col = col.child(group(&p, "From other apps", None, card));
        }
        col.into_any_element()
    }

    /// A row whose title opens the skill's store page (when it has one).
    fn skill_row(&self, key: &str, title: String, desc: String, open: Option<Value>, control: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut left = div()
            .id(SharedString::from(format!("skill_open_{key}")))
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap(px(2.))
            .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(title))
            .when(!desc.is_empty(), |d| d.child(div().text_size(px(11.5)).line_height(px(17.)).text_color(p.ink_muted).child(desc)));
        if let Some(v) = open {
            left = left.cursor_pointer().on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                this.skill_open_store(v.clone());
                cx.notify();
            }));
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .w_full()
            .py(px(12.))
            .child(left)
            .child(div().flex().flex_none().items_center().gap(px(8.)).child(control))
            .into_any_element()
    }

    fn store_row(&self, v: &Value, installed: bool, busy: Option<&str>, busy_any: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = str_of(v, "id");
        let title = v.get("title").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| humanize(&str_of(v, "name")));
        let mut desc = str_of(v, "description");
        if let Some(n) = v.get("installs").and_then(Value::as_u64).filter(|n| *n > 0) {
            desc = if desc.is_empty() { plural(n, "install") } else { format!("{desc} · {}", plural(n, "install")) };
        }
        let control = if installed {
            badge(&p, "Added", Tone::Success)
        } else if busy == Some(id.as_str()) {
            muted(&p, "Adding…").into_any_element()
        } else {
            let (i, t) = (id.clone(), title.clone());
            widgets::button(format!("skill_add_{id}"), "Add", BtnKind::Secondary, &p, busy_any, cx, move |this, _w, cx| {
                this.skill_install(i.clone(), t.clone());
                cx.notify();
            })
        };
        self.skill_row(&id, title, desc, Some(v.clone()), control, cx)
    }

    fn skill_pack(&self, pk: &Value, added: &[Value], cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (running, progress, last, busy) = read(|s| (s.pack_running, s.pack_progress, s.pack_last.clone(), s.busy.clone()));
        let title = str_of(pk, "title");
        let skills = list_of(pk, "skills");
        let total = skills.len();
        let have: Vec<String> = added.iter().map(|v| str_of(v, "name")).collect();
        let missing = skills.iter().filter(|s| !have.contains(&str_of(s, "name"))).count();
        let busy_any = busy.is_some();

        let mut actions = div().flex().flex_row().flex_wrap().items_center().gap(px(8.));
        if running {
            let label = match progress {
                Some((done, t)) if done > 0 => format!("Adding {} of {t}", done.min(t)),
                _ => "Adding…".to_string(),
            };
            actions = actions.child(muted(&p, label));
        } else if busy.as_deref() == Some("pack") {
            actions = actions.child(muted(&p, "Removing…"));
        } else {
            if added.is_empty() {
                actions = actions.child(widgets::button("skill_pack_add", format!("Add all {total}"), BtnKind::Primary, &p, busy_any, cx, |this, _w, cx| {
                    this.skill_pack_install();
                    cx.notify();
                }));
            } else if missing > 0 {
                actions = actions.child(widgets::button("skill_pack_add", format!("Add the other {missing}"), BtnKind::Secondary, &p, busy_any, cx, |this, _w, cx| {
                    this.skill_pack_install();
                    cx.notify();
                }));
            } else {
                actions = actions.child(badge(&p, "Added", Tone::Success));
            }
            if !added.is_empty() {
                let names = have.clone();
                actions = actions.child(ask_button("skill_pack_remove", "Remove all", Confirm {
                    title: "Remove all of these skills?".into(),
                    body: format!("zWork stops using its {}. You can add them again any time.", plural(added.len() as u64, "skill")).into(),
                    keep: "Keep skills".into(),
                    confirm: "Remove all".into(),
                    action: act(move |this, _, cx| {
                        this.skill_pack_remove(names.clone());
                        cx.notify();
                    }),
                }, &p, cx));
            }
        }

        // Only skills still missing need a word.
        let mut note = None;
        if let Some(l) = last.filter(|_| !running) {
            if let Some(code) = l.get("error").and_then(Value::as_str) {
                if missing > 0 {
                    note = Some(friendly_store_error(&format!("\"error\":\"{code}\""), None));
                }
            } else {
                let failed: Vec<Value> = list_of(&l, "failed").into_iter().filter(|f| !have.contains(&str_of(f, "name"))).collect();
                if let Some(first) = failed.first() {
                    let names = failed.iter().map(|f| pack_title(&str_of(f, "name"))).collect::<Vec<_>>().join(", ");
                    note = Some(format!(
                        "{} {} added ({names}). {}",
                        plural(failed.len() as u64, "skill"),
                        if failed.len() == 1 { "wasn't" } else { "weren't" },
                        friendly_store_error(&format!("\"error\":\"{}\"", str_of(first, "error")), Some(&pack_title(&str_of(first, "name"))))
                    ));
                }
            }
        }

        let blurb = format!("{total} skills from Anthropic that work together: chase unpaid invoices, pay bills, close the month, get payroll and taxes ready, sort your inbox, check contracts and write proposals. They work from what you give them, like a spreadsheet export, a PDF or a pasted email, and ask before anything is sent or paid.");
        let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.));
        for s in &skills {
            let added_here = have.contains(&str_of(s, "name"));
            let v = json!({ "id": str_of(s, "id"), "name": str_of(s, "name"), "source": str_of(pk, "source"), "title": pack_title(&str_of(s, "name")) });
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("skill_pack_{}", str_of(s, "id"))))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.line)
                    .text_size(px(12.))
                    .text_color(p.ink_soft)
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.overlay_hover).text_color(p.ink))
                    .when(added_here, |d| d.child(widgets::icon(IconName::Check, p.success, 11.)))
                    .child(pack_title(&str_of(s, "name")))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.skill_open_store(v.clone());
                        cx.notify();
                    })),
            );
        }
        let card = settings_card(&p)
            .py(px(16.))
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_start()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(240.))
                            .gap(px(4.))
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(title.clone()))
                            .child(div().text_size(px(13.)).line_height(px(20.)).text_color(p.ink_soft).child(blurb)),
                    )
                    .child(actions),
            )
            .when_some(note, |d, n| d.child(error_line(&p, n)))
            .child(chips)
            .child(muted(&p, "Each skill adds a one-line note to every chat. zWork reads a skill in full only when a task needs it."));
        group(&p, "A ready-made set", None, card)
    }

    fn skill_detail(&self, skill: Value, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = str_of(&skill, "id");
        let (detail, busy, error) = read(|s| (s.detail.clone().filter(|(d, _)| *d == id).map(|(_, r)| r), s.busy.clone(), s.error.clone()));
        let name = detail.as_ref().and_then(|d| d.as_ref().ok()).map(|d| str_of(d, "name")).unwrap_or_else(|| str_of(&skill, "name"));
        let title = skill.get("title").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| humanize(&name));
        let owner = str_of(&skill, "source").split('/').next().unwrap_or_default().to_string();

        let back = div().flex().child(widgets::button("skill_back", "Back to skills", BtnKind::Ghost, &p, false, cx, |_this, _w, cx| {
            with(|s| {
                s.open = None;
                s.error = None;
            });
            cx.notify();
        }));
        let mut col = div().flex().flex_col().gap(px(20.)).w_full().child(back).child(panel_header(&p, &title, &format!("Shared by {owner} on skills.sh")));

        let d = match detail {
            None => return col.child(muted(&p, "Loading this skill…")).into_any_element(),
            Some(Err(e)) => {
                let i = id.clone();
                return col
                    .child(error_line(&p, format!("Couldn't load this skill. {e}")))
                    .child(div().flex().child(widgets::button("skill_detail_retry", "Try again", BtnKind::Secondary, &p, false, cx, move |this, _w, cx| {
                        fetch_detail(this.api.clone(), i.clone());
                        cx.notify();
                    })))
                    .into_any_element();
            }
            Some(Ok(d)) => d,
        };
        let inst = d.get("installed").filter(|v| v.is_object());
        let from_store = inst.and_then(|v| v.get("from_store")).and_then(Value::as_bool) == Some(true);
        let update = inst.and_then(|v| v.get("update")).and_then(Value::as_bool) == Some(true);
        let busy_here = busy.is_some();

        // Actions
        let mut actions = div().flex().flex_row().flex_wrap().items_center().gap(px(8.));
        if busy.as_deref() == Some(id.as_str()) {
            actions = actions.child(muted(&p, if inst.is_some() { "Updating…" } else { "Adding…" }));
        } else if busy.as_deref() == Some(name.as_str()) {
            actions = actions.child(muted(&p, "Removing…"));
        } else if from_store {
            actions = actions.child(badge(&p, if update { "Update available" } else { "Added" }, if update { Tone::Info } else { Tone::Success }));
            let nm = name.clone();
            actions = actions.child(ask_button(format!("skill_d_remove_{id}"), "Remove", Confirm {
                title: format!("Remove {}?", quoted(&title)).into(),
                body: "zWork stops using this skill. You can add it again from the store any time.".into(),
                keep: "Keep skill".into(),
                confirm: "Remove skill".into(),
                action: act(move |this, _, cx| {
                    this.skill_remove(nm.clone());
                    cx.notify();
                }),
            }, &p, cx));
            if update {
                let (i, t) = (id.clone(), title.clone());
                actions = actions.child(ask_button(format!("skill_update_{id}"), "Update", Confirm {
                    title: format!("Update {}?", quoted(&title)).into(),
                    body: "The new version replaces the one you have. You can't go back to the old one.".into(),
                    keep: "Keep this version".into(),
                    confirm: "Update skill".into(),
                    action: act(move |this, _, cx| {
                        this.skill_install(i.clone(), t.clone());
                        cx.notify();
                    }),
                }, &p, cx));
            }
        } else if inst.is_some() {
            actions = actions.child(badge(&p, "Already in zWork", Tone::Success));
        } else {
            let (i, t) = (id.clone(), title.clone());
            actions = actions.child(widgets::button("skill_d_add", "Add to zWork", BtnKind::Primary, &p, busy_here, cx, move |this, _w, cx| {
                this.skill_install(i.clone(), t.clone());
                cx.notify();
            }));
        }
        if from_store {
            let ask = format!("Use the {name} skill to help me with ");
            actions = actions.child(widgets::button("skill_try", "Try it in a chat", BtnKind::Secondary, &p, false, cx, move |this, _w, cx| {
                this.new_chat(cx);
                this.pending_composer_set = Some(ask.clone());
                cx.notify();
            }));
        }
        col = col.child(actions);
        let flags: Vec<String> = list_of(&d, "flags").iter().filter_map(Value::as_str).map(str::to_string).collect();
        if crate::ui::views::ui_expanded(&format!("skill_update:{id}")) {
            let extra = if flags.is_empty() { "" } else { " The new version's programs are flagged below." };
            col = col.child(muted(&p, format!("Updating replaces this skill's files. Changes made to them since you added it will be lost.{extra}")));
        } else if crate::ui::views::ui_expanded(&format!("skill_d_remove:{id}")) {
            col = col.child(muted(&p, "zWork will stop using this skill. You can add it again from the store any time."));
        }

        let own = str_of(&d, "description");
        let desc = skill.get("description").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty()).unwrap_or_else(|| own.clone());
        col = col.child(div().max_w(px(560.)).text_size(px(14.)).line_height(px(22.)).text_color(p.ink_soft).child(desc.clone()));
        if desc != own && !own.is_empty() {
            col = col.child(muted(&p, format!("In its own words: {own}")).max_w(px(560.)));
        }
        if let Some(e) = error {
            col = col.child(error_line(&p, e));
        }

        // What the install scan saw in its programs.
        let scripts = d.get("scripts").and_then(Value::as_u64).unwrap_or(0);
        if scripts > 0 {
            let them = if scripts == 1 { "it" } else { "them" };
            let mut text = format!("This skill comes with {} zWork may run on your computer. ", plural(scripts, "small program"));
            let flagged: Vec<&str> = flags.iter().filter_map(|f| scan_flag_text(f)).collect();
            if flagged.is_empty() {
                text.push_str(&format!("A quick look at {them} found nothing that stood out."));
            } else {
                let found = if scripts == 1 { "it found it" } else { "them found they" };
                text.push_str(&format!("A quick look at {found} {}.", flagged.join(", ")));
            }
            if d.get("scan_partial").and_then(Value::as_bool) == Some(true) {
                text.push_str(" Some files were too big to check.");
            }
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(10.))
                    .w_full()
                    .p(px(14.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(alpha(p.warning, 0.30))
                    .bg(alpha(p.warning, 0.10))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(p.ink_soft)
                    .child(widgets::icon(IconName::TriangleAlert, p.warning, 14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(6.))
                            .child(text)
                            .child("This is a quick check, not a guarantee. Only add it if you trust who shared it."),
                    ),
            );
        }

        // What it tells zWork
        let mut instructions = str_of(&d, "instructions");
        if d.get("truncated").and_then(Value::as_bool) == Some(true) {
            instructions.push('…');
        }
        let card = settings_card(&p).py(px(14.)).child(
            div().text_size(px(12.5)).line_height(px(19.)).text_color(p.ink_soft).whitespace_normal().child(instructions),
        );
        col = col.child(group(&p, "What it tells zWork", None, card));

        // Details
        let license = d.get("license").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("Not stated").to_string();
        let files = d.get("files").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
        let mut card = settings_card(&p).py(px(8.)).child(self.value_row("Licence", &license, false)).child(self.value_row("Files", &files.to_string(), false));
        if let Some(n) = skill.get("installs").and_then(Value::as_u64).filter(|n| *n > 0) {
            card = card.child(self.value_row("Installs", &n.to_string(), false));
        }
        let url = str_of(&d, "url");
        if !url.is_empty() {
            let u = url.clone();
            card = card.child(self.setting_row(
                "Source",
                &url,
                widgets::button("skill_source_open", "Open", BtnKind::Ghost, &p, false, cx, move |_this, _w, _cx| {
                    let _ = open_url(&u);
                }),
            ));
        }
        col = col.child(group(&p, "Details", None, card));
        col.child(muted(
            &p,
            "A skill is mostly written instructions. It doesn't connect zWork to any new apps or accounts, and you can remove it any time.",
        ))
        .into_any_element()
    }
}

/// After an add or remove: reload what's installed and the open skill's page.
fn refresh_after_change(api: crate::api::Api, open_id: Option<String>) {
    fetch_installed(api.clone());
    if let Some(id) = open_id.filter(|id| read(|s| s.open.as_ref().is_some_and(|o| str_of(o, "id") == *id))) {
        fetch_detail(api, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `super::*` brings in gpui's `test` macro; use the standard one.
    use core::prelude::v1::test;

    #[test]
    fn humanize_names() {
        assert_eq!(humanize("meeting-notes"), "Meeting notes");
        assert_eq!(humanize("anthropic:ap_processor"), "Ap processor");
        assert_eq!(humanize(""), "");
        assert_eq!(pack_title("ap-processor"), "Accounts payable");
    }

    #[test]
    fn store_errors_read_as_sentences() {
        assert_eq!(
            friendly_store_error(r#"{"error":"skill_name_taken"}"#, Some("Invoices")),
            "You already have a skill called Invoices, so this one wasn't added."
        );
        assert_eq!(friendly_store_error(r#"{"error":"skill_md_missing"}"#, None), "This skill isn't set up in a way zWork can use.");
        assert_eq!(friendly_store_error("boom", None), "Something went wrong. Try again.");
    }

    #[test]
    fn installed_skills_split_into_sections() {
        let list = vec![
            json!({ "name": "mine", "source": "user" }),
            json!({ "name": "ap-processor", "source": "user", "store_id": "anthropic/pack/ap-processor" }),
            json!({ "name": "docx", "source": "bundled" }),
            json!({ "name": "pdf", "source": "bundled" }),
            json!({ "name": "internal-helper", "source": "bundled" }),
            json!({ "name": "theirs", "source": "claude" }),
        ];
        let (added, pack, included, behind, others) = split_installed(&list, &["anthropic/pack/ap-processor".into()]);
        assert_eq!(added.len(), 1);
        assert_eq!(pack.len(), 1);
        // Included keeps the house order: pdf before docx.
        assert_eq!(included.iter().map(|v| str_of(v, "name")).collect::<Vec<_>>(), ["pdf", "docx"]);
        assert_eq!(behind, 1);
        assert_eq!(others.len(), 1);
    }
}
