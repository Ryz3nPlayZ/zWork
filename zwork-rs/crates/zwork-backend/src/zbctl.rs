// Browser control via embedded WebSocket bridge to the Chrome extension.
// Uses browser_bridge.rs internally — no external Python daemon needed.
// The Chrome extension connects to ws://127.0.0.1:8787/ws directly.

use serde_json::json;

/// Navigate the user's Chrome to a URL.
pub async fn navigate(url: &str, tab_id: Option<u32>) -> Result<String, String> {
    crate::browser_bridge::send_command("navigate", on_tab(json!({"url": url}), tab_id)).await
}

/// Open a URL in a new tab (in zWork's tab group). Returns the new tab.
/// `active: false` opens it behind the current tab, so a side panel chat stays in view.
pub async fn open(url: &str, active: bool) -> Result<String, String> {
    crate::browser_bridge::send_command("open", json!({"url": url, "active": active})).await
}

/// Aim an action at one tab; without one the extension uses the active tab.
fn on_tab(mut params: serde_json::Value, tab_id: Option<u32>) -> serde_json::Value {
    if let Some(tid) = tab_id {
        params["tabId"] = json!(tid);
    }
    params
}

/// Get a structured snapshot of the current browser page.
pub async fn snapshot(max_items: u32, tab_id: Option<u32>) -> Result<String, String> {
    crate::browser_bridge::send_command("snapshot", on_tab(json!({"max_items": max_items}), tab_id)).await
}

/// Click an element on the page by its element ID.
pub async fn click(element_id: u32, tab_id: Option<u32>) -> Result<String, String> {
    page_changed_is_success(crate::browser_bridge::send_command("click", on_tab(json!({"elementId": element_id}), tab_id)).await)
}

/// A click that opens another page unloads the content script before it can
/// reply, which surfaces as "message channel closed". The click happened, so
/// report it as done rather than as a failure the model would retry.
fn page_changed_is_success(result: Result<String, String>) -> Result<String, String> {
    match result {
        Err(e) if e.contains("message channel closed") || e.contains("Receiving end does not exist") => Ok(
            "Done. The page changed after this action (it probably opened a new page). Take a new snapshot before the next step."
                .to_string(),
        ),
        other => other,
    }
}

/// Plain guidance when a page's security policy refuses scripts.
fn explain_eval_error(e: String) -> String {
    if e.contains("unsafe-eval") || e.contains("Content Security Policy") {
        "This page doesn't allow running scripts. Read it with browser_snapshot (or browser_screenshot) and act on it with browser_click / browser_type instead of browser_eval.".to_string()
    } else {
        e
    }
}

/// Type text into an input field on the page.
pub async fn type_text(element_id: u32, text: &str, tab_id: Option<u32>) -> Result<String, String> {
    page_changed_is_success(
        crate::browser_bridge::send_command("type", on_tab(json!({"elementId": element_id, "text": text}), tab_id)).await,
    )
}

/// Execute JavaScript in the current page.
pub async fn eval(expression: &str, tab_id: Option<u32>) -> Result<String, String> {
    crate::browser_bridge::send_command("eval", on_tab(json!({"expression": expression}), tab_id))
        .await
        .map_err(explain_eval_error)
}

/// Scroll the current page.
pub async fn scroll(direction: &str, amount: Option<i32>, tab_id: Option<u32>) -> Result<String, String> {
    let mut params = json!({"direction": direction});
    if let Some(amt) = amount {
        params["amount"] = json!(amt);
    }
    crate::browser_bridge::send_command("scroll", on_tab(params, tab_id)).await
}

/// List all browser tabs.
pub async fn tabs() -> Result<String, String> {
    crate::browser_bridge::send_command("tabs", json!({})).await
}

/// Take a screenshot of the current browser tab.
pub async fn screenshot(tab_id: Option<u32>) -> Result<String, String> {
    crate::browser_bridge::send_command("screenshot", on_tab(json!({}), tab_id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_after_click_counts_as_done() {
        let r = page_changed_is_success(Err("A listener indicated an asynchronous response by returning true, but the message channel closed before a response was received".into()));
        assert!(r.unwrap().starts_with("Done."));
        assert!(page_changed_is_success(Err("No active tab".into())).is_err());
    }

    #[test]
    fn script_blocked_pages_get_plain_guidance() {
        let e = explain_eval_error("Evaluating a string as JavaScript violates the following Content Security Policy directive because 'unsafe-eval' is not an allowed source".into());
        assert!(e.contains("browser_snapshot"));
        assert_eq!(explain_eval_error("No active tab".into()), "No active tab");
    }
}
