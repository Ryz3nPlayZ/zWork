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
    pub(super) fn render_today_widgets(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = WIDGETS.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|l| !l.is_empty())?;
        let p = self.palette;
        let mut rows = Vec::new();
        for w in &list {
            let id = s(w, "id");
            let title = s(w, "title");
            let mut actions = div().flex().flex_row().flex_none().items_center().gap(px(4.));
            // A widget drawn from a spec has no page of its own.
            if w.get("ui").and_then(Value::as_str).is_none_or(str::is_empty) {
                let url = widget_page_url(self.api.base(), &id, w.get("updated_at").and_then(Value::as_i64).unwrap_or(0), p.is_dark);
                actions = actions.child(vbtn(format!("widget_open_{id}"), Some(IconName::ExternalLink), "Open", VBtn::Ghost, false, &p, cx, move |_this, _w, _cx| {
                    let _ = crate::cloud_auth::open_url(&url);
                }));
            }
            let prompt = format!("Change my \"{title}\" widget (id {id}): ");
            actions = actions.child(vbtn(format!("widget_change_{id}"), Some(IconName::SquarePen), "Change", VBtn::Ghost, false, &p, cx, move |this, window, cx| {
                let prompt = prompt.clone();
                this.composer.update(cx, |state, cx| state.set_value(prompt, window, cx));
                this.new_chat(cx);
                this.open_view(View::Chat, window, cx);
            }));
            let rid = id.clone();
            actions = actions.children(confirm_action_button(format!("widget_remove_{id}"), format!("widget_remove:{id}"), "Remove", "Yes, remove", &p, cx, move |this, _w, cx| {
                this.widget_remove(rid.clone(), cx)
            }));
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .px(px(16.))
                    .py(px(10.))
                    .child(widgets::icon(IconName::LayoutDashboard, p.ink_faint, 15.))
                    .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(p.ink).whitespace_nowrap().text_ellipsis().child(title))
                    .child(actions)
                    .into_any_element(),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .w_full()
                .pt(px(8.))
                .child(section_heading(&p, "Your widgets", Some(list.len()), Some("Pages zWork made for your Home. They open in your browser.")))
                .child(self.today_list_card(rows))
                .into_any_element(),
        )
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
