//! Home's widgets, from the React `useWidgets` / `WidgetFrame`: the list
//! refreshes every 15 seconds while Home is open, a widget page opens in the
//! browser, and a widget can be changed in chat or removed.
//!
//! shortcut: widget pages open in the browser instead of inside Home (no
//! embedded web view here), so a widget's saved state (`/state`) and the
//! theme bridge aren't wired; upgrade when Home can host a web view.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::genui::V;

use super::*;

/// `api.widgetPageUrl`: the page, versioned so an edited widget isn't cached.
pub(crate) fn widget_page_url(base: &str, id: &str, updated_at: i64, dark: bool) -> String {
    format!("{base}/api/widgets/{}/page?v={updated_at}&scheme={}", crate::api::urlencode(id), if dark { "dark" } else { "light" })
}

/// None until the first load.
static WIDGETS: Mutex<Option<Vec<Value>>> = Mutex::new(None);
static POLLING: AtomicBool = AtomicBool::new(false);

/// Each spec widget read once per version (id → updated_at, resolved spec), not on every frame.
static SPECS: Mutex<Option<HashMap<String, (i64, Arc<V>)>>> = Mutex::new(None);

fn set_widgets(v: Option<Vec<Value>>) {
    if let Some(list) = &v {
        if let Some(specs) = SPECS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            specs.retain(|id, _| list.iter().any(|w| s(w, "id") == *id));
        }
    }
    *WIDGETS.lock().unwrap_or_else(|e| e.into_inner()) = v;
}

fn spec_root(id: &str, updated: i64, spec: &str) -> Arc<V> {
    let mut specs = SPECS.lock().unwrap_or_else(|e| e.into_inner());
    let specs = specs.get_or_insert_with(HashMap::new);
    if let Some((at, root)) = specs.get(id) {
        if *at == updated {
            return root.clone();
        }
    }
    let root = Arc::new(crate::genui::resolve(&crate::genui::parse(spec)));
    specs.insert(id.to_string(), (updated, root.clone()));
    root
}

impl Root {
    fn widgets_fetch(&self, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            if let Ok(v) = api.get("/api/widgets").await {
                set_widgets(Some(v.get("widgets").and_then(Value::as_array).cloned().unwrap_or_default()));
                let _ = tx.send(()).await;
            }
        });
        cx.spawn(async move |this, cx| {
            if rx.recv().await.is_ok() {
                let _ = this.update(cx, |_root, cx| cx.notify());
            }
        })
        .detach();
    }

    /// Loads the widgets and keeps them fresh until Home is left.
    pub(crate) fn widgets_open(&mut self, cx: &mut Context<Self>) {
        self.widgets_fetch(cx);
        if POLLING.swap(true, Ordering::SeqCst) {
            return;
        }
        cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| loop {
            cx.background_executor().timer(Duration::from_secs(15)).await;
            let alive = this
                .update(cx, |root, cx| {
                    if root.view != View::Today {
                        return false;
                    }
                    root.widgets_fetch(cx);
                    true
                })
                .unwrap_or(false);
            if !alive {
                POLLING.store(false, Ordering::SeqCst);
                return;
            }
        })
        .detach();
    }

    fn widget_remove(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(list) = WIDGETS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            list.retain(|w| s(w, "id") != id);
        }
        cx.notify();
        let api = self.api.clone();
        runtime().spawn(async move {
            let _ = api.delete(&format!("/api/widgets/{}", crate::api::urlencode(&id))).await;
        });
    }

    /// Each widget as a Home block; None until the first load. A widget drawn from a
    /// spec shows its content; a page widget is a line that opens it.
    pub(super) fn home_widget_blocks(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Vec<super::dashboard::Block>> {
        let list = WIDGETS.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let p = self.palette;
        let mut blocks = Vec::new();
        for w in &list {
            let id = s(w, "id");
            let title = s(w, "title");
            let updated = w.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
            let prompt = format!("Change my \"{title}\" widget (id {id}): ");
            let change = {
                let prompt = prompt.clone();
                page::icon_button(format!("widget_change_{id}"), IconName::Pencil, format!("Change {title}"), &p, window, cx, move |this, w, cx| this.ask_in_new_chat(&prompt, w, cx))
            };
            let body = match w.get("ui").and_then(Value::as_str).filter(|u| !u.trim().is_empty()) {
                Some(spec) => {
                    let root = spec_root(&id, updated, spec);
                    div().px(px(16.)).pb(px(16.)).min_w(px(0.)).child(self.render_spec_widget(&id, &root, window, cx)).into_any_element()
                }
                None => {
                    let url = widget_page_url(self.api.base(), &id, updated, p.is_dark);
                    let when = if updated > 0 { format!("Updated {}", page::time_or_day(updated)) } else { String::new() };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(14.))
                        .pb(px(14.))
                        .child(div().flex_1().min_w(px(0.)).text_size(px(12.5)).text_color(p.ink_soft).child(when))
                        .child(page::button(format!("widget_open_{id}"), "Open", page::Kind::Secondary).small().on(&p, window, cx, move |_, _, _| {
                            let _ = crate::open::open_url(&url);
                        }))
                        .into_any_element()
                }
            };
            blocks.push(super::dashboard::Block {
                id: format!("widget:{id}"),
                title: title.clone().into(),
                meta: None,
                actions: vec![change],
                menu: self.widget_menu_items(&id, &title, &prompt),
                ink: false,
                body,
            });
        }
        Some(blocks)
    }

    fn widget_menu_items(&self, id: &str, title: &str, prompt: &str) -> Vec<page::MenuItem> {
        let prompt = prompt.to_string();
        let change = page::menu_item("Change in chat", IconName::Pencil, move |this, window, cx| this.ask_in_new_chat(&prompt, window, cx));
        let (rid, name) = (id.to_string(), title.to_string());
        let remove = page::danger_item("Remove widget", IconName::Trash, move |this, _, cx| {
            let id = rid.clone();
            let question = page::Confirm {
                title: format!("Remove {}?", page::quoted(&name)).into(),
                body: "It goes away for good. You can ask zWork to make it again.".into(),
                keep: "Keep it".into(),
                confirm: "Remove".into(),
                action: page::act(move |this, _, cx| this.widget_remove(id.clone(), cx)),
            };
            this.ask(question, cx);
        });
        vec![change, remove]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn page_urls_carry_version_and_scheme() {
        assert_eq!(widget_page_url("http://127.0.0.1:8799", "w 1", 42, true), "http://127.0.0.1:8799/api/widgets/w%201/page?v=42&scheme=dark");
        assert!(widget_page_url("http://x", "a", 0, false).ends_with("scheme=light"));
    }
}
