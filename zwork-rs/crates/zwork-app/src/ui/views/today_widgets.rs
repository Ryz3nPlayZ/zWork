//! Home's widgets, from the React `useWidgets` / `WidgetFrame`: the list
//! refreshes every 15 seconds while Home is open, a widget page opens in the
//! browser, and a widget can be changed in chat or removed.
//!
//! shortcut: widget pages open in the browser instead of inside Home (no
//! embedded web view here), so a widget's saved state (`/state`) and the
//! theme bridge aren't wired; upgrade when Home can host a web view.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use super::*;

/// `api.widgetPageUrl`: the page, versioned so an edited widget isn't cached.
pub(crate) fn widget_page_url(base: &str, id: &str, updated_at: i64, dark: bool) -> String {
    format!("{base}/api/widgets/{}/page?v={updated_at}&scheme={}", crate::api::urlencode(id), if dark { "dark" } else { "light" })
}

/// None until the first load.
static WIDGETS: Mutex<Option<Vec<Value>>> = Mutex::new(None);
static POLLING: AtomicBool = AtomicBool::new(false);

fn set_widgets(v: Option<Vec<Value>>) {
    *WIDGETS.lock().unwrap_or_else(|e| e.into_inner()) = v;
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

    /// The "Your widgets" section on Home; nothing until there is one.
    pub(super) fn render_today_widgets(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = WIDGETS.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|l| !l.is_empty())?;
        let p = self.palette;
        let mut rows = Vec::new();
        for w in &list {
            let id = s(w, "id");
            let title = s(w, "title");
            let updated = w.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
            let tile = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(32.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .child(widgets::icon(IconName::LayoutDashboard, p.ink_soft, 16.));
            let mut row = page::list_row(format!("widget_{id}"), title.clone()).leading(tile.into_any_element());
            if updated > 0 {
                row = row.second(format!("Updated {}", page::time_or_day(updated)));
            }
            // A widget drawn from a spec has no page of its own.
            if w.get("ui").and_then(Value::as_str).is_none_or(str::is_empty) {
                let url = widget_page_url(self.api.base(), &id, updated, p.is_dark);
                row = row.trailing(page::button(format!("widget_open_{id}"), "Open", page::Kind::Secondary).small().on(&p, window, cx, move |_, _, _| {
                    let _ = crate::open::open_url(&url);
                }));
            }
            let prompt = format!("Change my \"{title}\" widget (id {id}): ");
            let change = page::menu_item("Change", IconName::SquarePen, move |this, window, cx| this.ask_in_new_chat(&prompt, window, cx));
            let (rid, name) = (id.clone(), title.clone());
            let remove = page::danger_item("Remove from Home…", IconName::Trash, move |this, _, cx| {
                let id = rid.clone();
                let question = page::Confirm {
                    title: format!("Remove {} from Home?", page::quoted(&name)).into(),
                    body: "zWork deletes this page. You can ask for it again in a chat.".into(),
                    keep: "Keep it".into(),
                    confirm: "Remove".into(),
                    action: page::act(move |this, _, cx| this.widget_remove(id.clone(), cx)),
                };
                this.ask(question, cx);
            });
            row = row.trailing(page::row_menu(format!("widget_more_{id}"), format!("More for {title}"), vec![change, remove], &p, window, cx));
            rows.push(row);
        }
        let count = rows.len();
        let list = page::list_group(rows, &p, window, cx);
        Some(page::section(&p, "Your widgets", Some(count), None, list).into_any_element())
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
