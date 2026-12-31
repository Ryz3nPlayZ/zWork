#[cfg(target_os = "macos")]
mod helper;
mod mcp_client;
mod types;

pub use types::{ActionResult, CaptureResult, PermissionStatus};

use mcp_client::McpClient;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use crate::sync_util::Unpoison;

/// Cached connection to the desktop-control helper. Held in a
/// `Mutex<Option<..>>` (not a `OnceCell`) so we can drop it on idle; see
/// [`teardown_driver`].
static CUA: Mutex<Option<Arc<McpClient>>> = Mutex::const_new(None);

/// Get or open the connection to the desktop-control helper. Connects on first
/// use, and again whenever the previous connection's process has exited.
pub async fn client() -> Result<Arc<McpClient>, String> {
    let mut guard = CUA.lock().await;
    if let Some(c) = guard.as_ref() {
        if c.is_alive().await {
            return Ok(c.clone());
        }
        tracing::info!("[desktop] connection to the helper ended; reconnecting");
        *guard = None;
    }
    #[cfg(target_os = "macos")]
    if !helper::daemon_up() {
        // The helper is about to start. Note whether it starts with Screen
        // Recording, so a later grant restarts it (see HELPER_LACKS_SCREEN).
        // Reads the route directly: read_status may take CUA, which we hold.
        if let Ok(v) = helper::permission_route(false).await {
            let sr = v.get("screen_recording").and_then(|b| b.as_bool()).unwrap_or(false);
            HELPER_LACKS_SCREEN.store(!sr, Ordering::SeqCst);
        }
    }
    let c = Arc::new(McpClient::connect().await?);
    *guard = Some(c.clone());
    Ok(c)
}

/// Timestamp of the most recent desktop *control* operation (capture, click,
/// type, key, scroll, set_value, launch_app). Read-only queries (list_apps,
/// check_permissions) don't count — only real control work should keep the
/// daemon alive. Read by [`idle_teardown_task`].
fn last_desktop_use() -> &'static std::sync::Mutex<Instant> {
    static V: OnceLock<std::sync::Mutex<Instant>> = OnceLock::new();
    V.get_or_init(|| std::sync::Mutex::new(Instant::now()))
}

/// Whether desktop control can run here: macOS builds ship the helper inside
/// zWork.app, Windows and Linux builds bundle the driver binary. A build
/// without one doesn't advertise tools the model would only fail at.
/// shortcut: a driver found only on PATH counts as missing off macOS; resolve PATH if anyone installs it that way.
pub fn driver_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        helper::app().is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::path::Path::new(&McpClient::find_cua_binary()).is_absolute()
    }
}

/// Mark that a desktop control operation just happened, extending the idle
/// window before the daemon is torn down.
pub fn mark_desktop_use() {
    if let Ok(mut g) = last_desktop_use().lock() {
        *g = Instant::now();
    }
}

/// Stop the helper's long-running process. Dropping our connection doesn't
/// stop it; this does. Idempotent and best-effort.
async fn stop_driver_process() {
    #[cfg(target_os = "macos")]
    helper::stop_daemon().await;
    #[cfg(not(target_os = "macos"))]
    {
        let bin = McpClient::find_cua_binary();
        let mut cmd = tokio::process::Command::new(&bin);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // no console window
        let _ = cmd
            .arg("stop")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .status()
            .await;
    }
    tracing::info!("[desktop] stopped the desktop-control helper");
}

/// Tear down the driver: drop the cached connection (kills our `cua-driver mcp`
/// proxy via `kill_on_drop`) and stop the persistent daemon. The next
/// `client()` call reconnects on demand. The daemon's idle cursor-overlay
/// render loop used to burn ~45% CPU (fixed upstream in cua-driver-rs 0.5.6,
/// PR #1865), but tearing down on task completion is still good hygiene — it
/// releases the process entirely instead of leaving it idle. Driven explicitly
/// by the agent via [`end_session`] (see the system prompt), with a long idle
/// backstop ([`idle_teardown_task`]) as a safety net for forgetful runs.
pub async fn teardown_driver() {
    {
        let mut guard = CUA.lock().await;
        *guard = None; // drop the Arc → kill_on_drop kills the mcp proxy
    }
    stop_driver_process().await;
}

/// Begin a desktop-control session: ensure the cua-driver daemon is up and
/// reachable. Called by the agent's `desktop_start_session` tool before the
/// first capture of a task. Idempotent — if already connected, returns
/// immediately. Also marks activity so the idle backstop doesn't immediately
/// tear down a freshly-started session.
pub async fn start_session() -> Result<(), String> {
    let _ = client().await?;
    mark_desktop_use();
    Ok(())
}

/// End a desktop-control session: tear the driver down completely. Called by
/// the agent's `desktop_end_session` tool once ALL desktop work for the task is
/// finished. Idempotent — safe to call when nothing is connected.
pub async fn end_session() -> Result<(), String> {
    teardown_driver().await;
    Ok(())
}

/// Idle backstop: how long after the last desktop control op the daemon stays
/// alive before the background loop tears it down. This is a SAFETY NET only —
/// the primary lifecycle is the agent calling `desktop_start_session` /
/// `desktop_end_session` explicitly (see the system prompt). The backstop
/// catches a forgotten session: long enough to never interrupt an active
/// multi-step task (inter-turn inference can take 10–30s and a sub-task can run
/// minutes), but finite so a forgotten session eventually releases the daemon.
/// Override with `ZWORK_IDLE_TEARDOWN_SECS`; set 0 to disable the backstop.
fn idle_backstop_secs() -> u64 {
    std::env::var("ZWORK_IDLE_TEARDOWN_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1800)
}

/// Background safety-net loop: tears the driver down once desktop control has
/// been idle for [`idle_backstop_secs`] — but only as a backstop. The agent is
/// expected to end the session explicitly via `desktop_end_session`; this only
/// fires if it doesn't. Spawned once at backend startup.
pub async fn idle_teardown_task() {
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let backstop = idle_backstop_secs();
        if backstop == 0 {
            continue; // backstop disabled
        }
        let idle_secs = last_desktop_use()
            .lock()
            .map(|g| g.elapsed().as_secs())
            .unwrap_or(0);
        if idle_secs < backstop {
            continue;
        }
        // Only tear down if a connection is currently held (driver is up).
        let held = CUA.lock().await.is_some();
        if !held {
            continue;
        }
        tracing::info!(
            "[cua] desktop control idle for {idle_secs}s (backstop {backstop}s) — tearing down driver daemon"
        );
        teardown_driver().await;
    }
}

/// Per-app target cache: `app name -> (pid, window_id)`. Populated by
/// `capture` / `launch_app`. cua-driver scopes its element-index map per
/// (pid, window_id) and replaces it on the next snapshot, so we must reuse the
/// exact window_id a capture returned for subsequent element-index actions.
struct TargetCache {
    /// app -> (pid, window_id, snapshot_id of the last capture, if any)
    by_app: HashMap<String, (i64, i64, Option<Value>)>,
    last_app: Option<String>,
}

fn cache() -> &'static std::sync::Mutex<TargetCache> {
    static CACHE: OnceLock<std::sync::Mutex<TargetCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        std::sync::Mutex::new(TargetCache {
            by_app: HashMap::new(),
            last_app: None,
        })
    })
}

/// Resolve an app name (e.g. "Safari", "Chrome") to a live pid via `list_apps`.
/// Case-insensitive exact match first, then substring ("Chrome" → "Google
/// Chrome"). Errors if the app isn't running (caller should `launch_app`).
async fn resolve_pid(app: &str) -> Result<i64, String> {
    let apps = list_apps().await?;
    let needle = app.to_lowercase();
    let mut exact: Option<(String, i64)> = None;
    let mut substr: Option<(String, i64)> = None;
    for a in &apps {
        let name = app_name_of(a);
        let pid = a.get("pid").and_then(|v| v.as_i64()).unwrap_or(0);
        let running = a.get("running").and_then(|v| v.as_bool()).unwrap_or(pid > 0);
        if !running {
            continue;
        }
        if name.to_lowercase() == needle {
            exact = Some((name.clone(), pid));
            break;
        }
        if name.to_lowercase().contains(&needle) && substr.is_none() {
            substr = Some((name.clone(), pid));
        }
    }
    match exact.or(substr) {
        Some((_, pid)) if pid > 0 => Ok(pid),
        Some((name, _)) => Err(format!(
            "{name} is installed but not running. Use desktop_launch_app to start it."
        )),
        None => Err(format!(
            "No running app matches \"{app}\". Use desktop_list_apps to see options, \
             or desktop_launch_app to start it."
        )),
    }
}

/// Resolve `(pid, window_id)` for an element-indexed action. Requires a prior
/// `desktop_capture` (or `desktop_launch_app`) for the target app — the iron
/// workflow. If `app` is None, uses the last captured/launched app.
async fn resolve_target(app: Option<&str>) -> Result<(i64, i64, Option<Value>), String> {
    let key = match app {
        Some(a) if !a.is_empty() => a.to_string(),
        _ => cache()
            .lock()
            .unwrap()
            .last_app
            .clone()
            .ok_or_else(|| {
                "No prior desktop_capture. Call desktop_capture(app=\"...\") first — \
                 element indices are only valid from the most recent capture."
                    .to_string()
            })?,
    };
    cache()
        .lock()
        .unwrap()
        .by_app
        .get(&key)
        .cloned()
        .ok_or_else(|| {
            format!(
                "No cached capture for \"{key}\". Call desktop_capture(app=\"{key}\") first \
                 — element indices are only valid from the most recent capture."
            )
        })
}

/// Address an element from the last capture: index + window + the capture's snapshot_id.
fn add_element(params: &mut Value, element: u32, window_id: i64, snap: &Option<Value>) {
    params["element_index"] = json!(element);
    if window_id > 0 {
        params["window_id"] = json!(window_id);
    }
    if let Some(s) = snap {
        params["snapshot_id"] = s.clone();
    }
}

/// Coerce an action result (click/type/key/etc.) into the ActionResult shape.
/// The MCP layer already turns JSON-RPC errors into Err, so reaching this with
/// a Value means the call succeeded; we read any detail fields defensively.
fn parse_action(result: Value, action: &str) -> Result<ActionResult, String> {
    Ok(ActionResult {
        ok: result.get("ok").and_then(|v| v.as_bool()).unwrap_or(true),
        message: result
            .get("message")
            .and_then(|v| v.as_str())
            .or_else(|| result.get("status").and_then(|v| v.as_str()))
            .unwrap_or("ok")
            .to_string(),
        action: action.to_string(),
    })
}

/// Resolve an on-screen `window_id` for `pid` via `list_windows`. The driver
/// requires `window_id` for both `get_window_state` and every element-indexed
/// action (element maps are scoped per window). Picks the first on-screen
/// window — v1 assumes a single primary window per app.
async fn resolve_window_id(c: &Arc<McpClient>, pid: i64) -> Result<i64, String> {
    let result = c
        .call("list_windows", json!({ "pid": pid, "on_screen_only": true }))
        .await?;
    let windows = result
        .as_array()
        .or_else(|| result.get("windows").and_then(|v| v.as_array()))
        .ok_or_else(|| {
            "list_windows returned no windows for this app. Open the app's \
             window (it may be minimized or on another Space) and retry."
                .to_string()
        })?;
    for w in windows {
        let wid = w
            .get("window_id")
            .or_else(|| w.get("id"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if wid > 0 {
            return Ok(wid);
        }
    }
    Err(
        "app has no on-screen window to capture. Restore/unminimize its window \
         and retry."
            .to_string(),
    )
}

/// Capture the accessibility tree of an app window (AX mode, no screenshot).
/// Returns a Markdown tree with `[element_index N]` tags the agent references
/// in click/type/set_value. Caches the window's (pid, window_id).
pub async fn capture(app: Option<&str>) -> Result<CaptureResult, String> {
    look_again(|| capture_with(app, false)).await.map(|(c, _)| c)
}

/// A window that has just opened can be without controls for a moment: reads up
/// to three more times, 0.7 s apart, before saying it has none.
async fn look_again<T, F>(mut read: impl FnMut() -> F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    let mut got = read().await;
    for _ in 0..3 {
        if !matches!(&got, Err(e) if e.contains("its accessibility tree came back empty")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        got = read().await;
    }
    got
}

/// A capture plus the driver's structured element list (`element_index`,
/// `role`, `label`, `value`, `is_password`, `frame` in screen coordinates),
/// tree only, no screenshot: the fast path for quick control and Guide.
pub async fn capture_elements(app: &str) -> Result<(CaptureResult, Vec<Value>), String> {
    capture_with(Some(app), true).await
}

async fn capture_with(app: Option<&str>, elements: bool) -> Result<(CaptureResult, Vec<Value>), String> {
    mark_desktop_use();
    let app_name = match app {
        Some(a) if !a.is_empty() => a.to_string(),
        _ => {
            return Err(
                "desktop_capture requires an app name (e.g. \"Safari\").".to_string(),
            )
        }
    };
    let pid = resolve_pid(&app_name).await?;
    let c = client().await?;

    // get_window_state requires window_id — resolve one via list_windows first.
    let window_id = resolve_window_id(&c, pid).await?;

    // Drivers from 0.73 attach a screenshot unless told not to, even in AX mode.
    let mut params = json!({ "pid": pid, "window_id": window_id, "capture_mode": "ax", "include_screenshot": false });
    if elements {
        params["tree_format"] = json!("both");
    }
    let result = c.call("get_window_state", params).await?;
    let element_list = result.get("elements").and_then(|v| v.as_array()).cloned().unwrap_or_default();

    // Cache the resolved (pid, window_id) so subsequent element-index actions
    // reuse the same window's element map without re-resolving.
    {
        let mut cache = cache().lock_unpoisoned();
        // cua-driver >= 0.22 rejects a bare element_index: it must come with the
        // snapshot_id of the capture that produced it.
        let snap = result.get("snapshot_id").filter(|v| !v.is_null()).cloned();
        cache.by_app.insert(app_name.clone(), (pid, window_id, snap));
        cache.last_app = Some(app_name.clone());
    }

    let window_title = result
        .get("window_title")
        .and_then(|v| v.as_str())
        .or_else(|| result.get("title").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let full_tree = result
        .get("tree_markdown")
        .and_then(|v| v.as_str())
        .or_else(|| result.get("markdown").and_then(|v| v.as_str()))
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            // Unknown shape — surface the raw payload so the agent isn't blind.
            serde_json::to_string_pretty(&result).unwrap_or_default()
        });

    // Cap the tree at roughly MAX_CAPTURE_ELEMENTS to keep the payload out of
    // the agent's context window. Dense apps (Slack, Electron, big pages) can
    // return thousands of `[element_index N]` lines — uncapped, a single
    // capture fills or overflows the context. We count elements by the
    // `[element_index N]` tag and truncate at the cap, reporting how many were
    // dropped so the agent knows indices beyond the cut are unavailable.
    let element_count = count_elements(&full_tree).max(element_list.len() as u32);
    let (tree_markdown, truncated) = truncate_tree(&full_tree, MAX_CAPTURE_ELEMENTS);

    // Empty element tree means the AX read came back blank — almost always a
    // missing macOS Accessibility grant on CuaDriver (the daemon can see the
    // window exists but can't introspect its controls). Surface this as a hard
    // error instead of a silent empty success, so the model doesn't declare
    // victory on a screen it can't actually read and start hallucinating
    // navigation that never happened. (Cache stays populated — the (pid,
    // window_id) resolved fine; only the element tree was empty. Re-capturing
    // after granting permission overwrites it.)
    if element_count == 0 && !cfg!(target_os = "macos") {
        return Err(format!(
            "Captured \"{app_name}\" but its accessibility tree came back empty \
             (0 elements): the app exposes no controls to automation. Try another \
             route (keyboard shortcuts, the browser_* tools, or bash)."
        ));
    }
    if element_count == 0 && permissions_granted_live().await == Some(true) {
        return Err(format!(
            "Captured \"{app_name}\" but its accessibility tree came back empty \
             (0 elements). Permissions are granted, so the window is either still \
             loading or draws its own controls. Wait a second and capture again; \
             if it stays empty, use keyboard shortcuts or the browser_* tools."
        ));
    }
    if element_count == 0 {
        return Err(format!(
            "Captured \"{app_name}\" but the accessibility tree came back empty \
             (0 elements). \"zWork Desktop Control\" is almost certainly \
             missing the macOS Accessibility permission; the user turns it on in \
             zWork under Settings → Desktop control, then retry. (A truly empty \
             window is rare; if this persists after granting, the app may expose \
             no on-screen controls.)"
        ));
    }

    Ok((
        CaptureResult {
            app: app_name,
            window_title,
            tree_markdown,
            truncated,
            element_count,
        },
        element_list,
    ))
}

/// Maximum number of `[element_index N]` elements kept in a capture's tree.
/// Mirrors Hermes Agent's default cap (100) — dense Electron apps can emit
/// 500+ AX nodes, and uncapped a single capture blows the agent's context.
const MAX_CAPTURE_ELEMENTS: usize = 100;

/// An actionable element's line: the Swift CuaDriver.app (macOS) tags it
/// `[element_index N]`, cua-driver-rs (Windows/Linux) writes `- [N] role`.
fn is_element_line(line: &str) -> bool {
    line.contains("[element_index")
        || line.trim_start().strip_prefix("- [").and_then(|r| r.split_once(']')).is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn count_elements(tree: &str) -> u32 {
    tree.lines().filter(|l| is_element_line(l)).count() as u32
}

/// Truncate the tree to at most `max_elements` element tags. The cut lands on a
/// line boundary after the max-th element so we never split a tag. If the tree
/// fits, it's returned unchanged with `truncated: false`.
fn truncate_tree(tree: &str, max_elements: usize) -> (String, bool) {
    if count_elements(tree) as usize <= max_elements {
        return (tree.to_string(), false);
    }
    let mut seen = 0;
    let mut cut_byte = tree.len();
    for (idx, line) in tree.lines().enumerate() {
        if is_element_line(line) {
            seen += 1;
            if seen == max_elements {
                // Keep this line; truncate starts on the next line. Find the
                // byte offset of the start of the next line.
                let mut consumed: usize = tree
                    .lines()
                    .take(idx + 1)
                    .map(|l| l.len() + 1) // +1 for the newline
                    .sum();
                // lines() drops trailing newlines; clamp to tree length.
                if consumed > tree.len() {
                    consumed = tree.len();
                }
                cut_byte = consumed;
                break;
            }
        }
    }
    let mut head = tree[..cut_byte].to_string();
    let dropped = count_elements(tree) - count_elements(&head);
    if dropped > 0 {
        head.push_str(&format!(
            "\n… truncated: {dropped} more elements not shown (capture capped at \
             {max_elements}). Scroll or narrow the target to see them.\n"
        ));
    }
    (head, dropped > 0)
}

/// Click an element by its index from the last capture of `app` (or the last
/// captured app if `app` is None).
pub async fn click(element: u32, app: Option<&str>) -> Result<ActionResult, String> {
    mark_desktop_use();
    let (pid, window_id, snap) = resolve_target(app).await?;
    let c = client().await?;
    let mut params = json!({ "pid": pid });
    add_element(&mut params, element, window_id, &snap);
    let result = c.call("click", params).await?;
    parse_action(result, "click")
}

/// Type text into the focused field, or a specific field if `element` is given.
/// Prefer `desktop_set_value` for dropdowns/sliders.
pub async fn type_text(
    text: &str,
    element: Option<u32>,
    app: Option<&str>,
) -> Result<ActionResult, String> {
    mark_desktop_use();
    let (pid, window_id, snap) = resolve_target(app).await?;
    let c = client().await?;
    let mut params = json!({ "pid": pid, "text": text });
    match element {
        Some(e) => add_element(&mut params, e, window_id, &snap),
        // Without a window the driver refuses apps with several windows (Chrome).
        None if window_id > 0 => params["window_id"] = json!(window_id),
        None => {}
    }
    let result = c.call("type_text", params).await?;
    parse_action(result, "type")
}

/// Press a key or key combination. `keys` uses "+" separators, e.g. "cmd+l",
/// "cmd+shift+g", "return", "escape". Single key → press_key; combo → hotkey.
/// A cached window_id routes combos through the NSMenu path, which delivers
/// menu equivalents (cmd+t, cmd+w, …) to native apps like Safari/Finder.
///
/// Catastrophic macOS combos (empty Trash, log out, lock screen, force-quit)
/// are hard-blocked before they reach the driver — independent of any approval
/// mode. These are irreversible one-keystroke accidents, not intentional work.
pub async fn key(keys: &str, app: Option<&str>) -> Result<ActionResult, String> {
    mark_desktop_use();
    let (pid, window_id, _) = resolve_target(app).await?;
    let parts: Vec<&str> = keys
        .split('+')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Err("keys is empty".to_string());
    }
    if let Some(reason) = blocked_key_combo(&parts) {
        return Err(reason.to_string());
    }
    let c = client().await?;
    let result = if parts.len() == 1 {
        let mut params = json!({ "pid": pid, "key": parts[0] });
        if window_id > 0 {
            params["window_id"] = json!(window_id);
        }
        c.call("press_key", params).await?
    } else {
        let mut params = json!({ "pid": pid, "keys": parts });
        if window_id > 0 {
            params["window_id"] = json!(window_id);
        }
        c.call("hotkey", params).await?
    };
    parse_action(result, "key")
}

/// Return a human-readable reason if `parts` is a catastrophic macOS combo that
/// must never be pressed, else `None`. Comparison is order- and case-insensitive
/// over the normalized key set.
fn blocked_key_combo(parts: &[&str]) -> Option<&'static str> {
    let mut norm: Vec<String> = parts
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    norm.sort();
    norm.dedup();
    let key: Vec<&str> = norm.iter().map(|s| s.as_str()).collect();
    let matches = |combo: &[&str]| -> bool {
        let mut c: Vec<&str> = combo.to_vec();
        c.sort();
        c.dedup();
        key == c
    };
    // Order of variants matters only for the returned reason.
    let blocklist: &[(&[&str], &str)] = &[
        // Empty the Trash (Finder) — irreversible data loss in one keystroke.
        (&["cmd", "shift", "backspace"], "blocked: empty-Trash combo (cmd+shift+backspace)"),
        // Force-delete / put-back-bypass.
        (&["cmd", "option", "backspace"], "blocked: force-delete combo (cmd+option+backspace)"),
        // Log out / force log out — kills the user's session instantly.
        (&["cmd", "shift", "q"], "blocked: log-out combo (cmd+shift+q)"),
        (&["cmd", "option", "shift", "q"], "blocked: force-log-out combo (cmd+option+shift+q)"),
        // Lock screen — harmless alone but commonly mis-fired mid-automation.
        (&["cmd", "ctrl", "q"], "blocked: lock-screen combo (cmd+ctrl+q)"),
    ];
    // Windows / Linux: Shift+Delete skips the Recycle Bin / Trash entirely.
    let elsewhere: &[(&[&str], &str)] = &[
        (&["shift", "delete"], "blocked: permanent-delete combo (shift+delete)"),
        (&["ctrl", "alt", "delete"], "blocked: security-screen combo (ctrl+alt+delete)"),
    ];
    let blocklist = if cfg!(target_os = "macos") { blocklist } else { elsewhere };
    for (combo, reason) in blocklist {
        if matches(combo) {
            return Some(reason);
        }
    }
    None
}

/// Scroll a direction by `amount` ticks (clamped 1–50). left/right scroll
/// horizontally.
pub async fn scroll(direction: &str, amount: i32, app: Option<&str>) -> Result<ActionResult, String> {
    mark_desktop_use();
    let (pid, window_id, _) = resolve_target(app).await?;
    let amount = amount.clamp(1, 50);
    let c = client().await?;
    let mut params = json!({ "pid": pid, "direction": direction, "by": "line", "amount": amount });
    if window_id > 0 {
        params["window_id"] = json!(window_id);
    }
    let result = c.call("scroll", params).await?;
    parse_action(result, "scroll")
}

/// Set a value on a UI element directly (AXValue / AXPress). The safe way to
/// pick a `<select>` option or move a slider — no focus reliance, no keystrokes.
pub async fn set_value(element: u32, value: &str, app: Option<&str>) -> Result<ActionResult, String> {
    mark_desktop_use();
    let (pid, window_id, snap) = resolve_target(app).await?;
    if window_id == 0 {
        return Err(
            "desktop_set_value needs a window_id from a prior desktop_capture. \
             Capture the app first."
                .to_string(),
        );
    }
    let c = client().await?;
    let mut params = json!({ "pid": pid, "value": value });
    add_element(&mut params, element, window_id, &snap);
    let result = c.call("set_value", params).await?;
    parse_action(result, "set_value")
}

/// Launch an app (backgrounded). Caches the returned pid + first window so the
/// agent can act without a separate capture.
///
/// Some stock macOS apps live outside `/Applications` and cua-driver's
/// name→bundle resolution can't find them by display name — notably Finder
/// (`/System/Library/CoreServices/Finder.app`), which returns the misleading
/// "No installed macOS app found for name 'Finder'." When cua-driver reports
/// that, fall back to `open -a <name>` (which LaunchServices resolves against
/// the full app registry, CoreServices included), then retry once so we still
/// get the pid/window to cache. The set of names that hit this is small and
/// fixed, so we pattern-match rather than maintaining a denylist.
pub async fn launch_app(app: &str) -> Result<ActionResult, String> {
    mark_desktop_use();
    let c = client().await?;
    let result = c.call("launch_app", json!({ "name": app })).await;

    // "No installed macOS app found" is cua-driver's name-resolution miss.
    // Stock macOS apps like Finder live under /System/Library/CoreServices and
    // aren't in cua-driver's app index, so resolve them via LaunchServices
    // (`open -a`) and retry the driver call — `open` will have brought the app
    // to the foreground, so the second call resolves to a running pid.
    let result = match result {
        Ok(r) => r,
        Err(msg) if needs_open_fallback(&msg, app) => {
            open_via_launchservices(app).await?;
            // Best-effort retry; ignore a second miss and let the caller see it.
            c.call("launch_app", json!({ "name": app })).await?
        }
        // Windows: the Start-menu entry the driver matched was a desktop app
        // (`{KnownFolder}\notepad.exe`), not a packaged one, so activating it
        // fails; `path` goes through ShellExecute's PATH / App Paths search.
        Err(msg) if cfg!(windows) && msg.contains("Failed to activate packaged app") => {
            c.call("launch_app", json!({ "path": app })).await?
        }
        Err(e) => return Err(e),
    };

    let pid = result.get("pid").and_then(|v| v.as_i64()).unwrap_or(0);
    let first_window = result
        .get("windows")
        .and_then(|v| v.as_array())
        .and_then(|wins| wins.first())
        .and_then(|w| {
            w.get("window_id")
                .or_else(|| w.get("id"))
                .and_then(|v| v.as_i64())
        })
        .unwrap_or(0);
    if pid > 0 {
        let mut cache = cache().lock_unpoisoned();
        cache.by_app.insert(app.to_string(), (pid, first_window, None));
        cache.last_app = Some(app.to_string());
    }
    parse_action(result, "launch_app")
}

/// True if a cua-driver launch error is a name-resolution miss on an app that
/// `open -a` can still resolve (Finder, System Settings, and other stock macOS
/// apps living under /System). cua-driver phrases this as
/// "No installed macOS app found for name '<name>'." — we additionally require
/// the app to look like a known system app so we don't paper over genuine
/// missing-app errors for arbitrary user input.
fn needs_open_fallback(msg: &str, app: &str) -> bool {
    if !msg.contains("No installed macOS app found") {
        return false;
    }
    // Stock macOS apps whose display name LaunchServices resolves but cua-driver
    // doesn't. Keep this narrow — over-broad matching would hide real failures
    // (e.g. a typo'd app name).
    matches!(
        app.trim().to_lowercase().as_str(),
        "finder"
            | "system settings"
            | "system preferences"
            | "activity monitor"
            | "keychain access"
            | "disk utility"
            | "console"
            | "terminal"
            | "textedit"
            | "calculator"
            | "notes"
            | "stickies"
            | "preview"
            | "screenshot"
            | "migration assistant"
    )
}

/// Launch an app via LaunchServices (`open -a <name>`). `open` resolves against
/// the full app registry (including /System/Library/CoreServices), unlike
/// cua-driver's /Applications-scoped index. Non-blocking on the UI: `-g` keeps
/// the new app in the background so we don't yank focus away mid-task.
async fn open_via_launchservices(app: &str) -> Result<(), String> {
    let status = tokio::process::Command::new("open")
        .arg("-a")
        .arg(app)
        .arg("-g")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .status()
        .await
        .map_err(|e| format!("fallback `open -a {app}` failed to spawn: {e}"))?;
    if !status.success() {
        return Err(format!(
            "fallback `open -a {app}` exited non-zero (status {status}). The app may \
             not be resolvable by LaunchServices under that name."
        ));
    }
    Ok(())
}

/// List running + installed apps. Defensive about the driver's response shape
/// (bare array or `{apps: [...]}`).
pub async fn list_apps() -> Result<Vec<Value>, String> {
    let c = client().await?;
    let result = c.call("list_apps", json!({})).await?;
    if let Some(arr) = result.as_array() {
        return Ok(arr.clone());
    }
    if let Some(arr) = result.get("apps").and_then(|v| v.as_array()) {
        return Ok(arr.clone());
    }
    Ok(vec![result])
}

/// Enumerate on-screen, layer-0 windows for the "Share Window" feature.
/// Returns `[{ window_id, pid, app_name, title, bounds }]` filtered to the
/// current Space. Excludes zWork's own windows so the user doesn't screenshot
/// the overlay or main window itself.
pub async fn list_on_screen_windows() -> Result<Vec<Value>, String> {
    let c = client().await?;
    let result = c
        .call("list_windows", json!({ "on_screen_only": true }))
        .await?;
    let windows = result
        .as_array()
        .or_else(|| result.get("windows").and_then(|v| v.as_array()))
        .cloned()
        .unwrap_or_default();
    // Filter out zWork's own windows (by app_name) so the picker doesn't show
    // the overlay or main window as a shareable target.
    let filtered: Vec<Value> = windows
        .into_iter()
        .filter(|w| {
            let app = w
                .get("app_name")
                .or_else(|| w.get("owner"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            // zWork's own windows, whatever the build calls itself ("zWork", "zWork Test", "zwork").
            !app.to_ascii_lowercase().starts_with("zwork")
        })
        .collect();
    Ok(filtered)
}

/// Capture a screenshot of a specific window (by window_id) as a PNG file.
/// Uses cua-driver's `get_window_state` with `capture_mode: "vision"` (screenshot
/// only, no AX walk) and `screenshot_out_file` (or the inline image) to write the PNG to disk. Returns
/// the path to the written file. The caller reads + base64-encodes it for the
/// vision model.
pub async fn capture_window_screenshot(window_id: i64) -> Result<String, String> {
    // Resolve the pid for this window_id from list_windows.
    let c = client().await?;
    let win_result = c
        .call("list_windows", json!({ "on_screen_only": true }))
        .await?;
    let windows = win_result
        .as_array()
        .or_else(|| win_result.get("windows").and_then(|v| v.as_array()))
        .cloned()
        .unwrap_or_default();
    let pid = windows
        .iter()
        .find_map(|w| {
            let wid = w
                .get("window_id")
                .or_else(|| w.get("id"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if wid == window_id {
                w.get("pid").and_then(|v| v.as_i64())
            } else {
                None
            }
        })
        .ok_or_else(|| format!("window_id {} not found among on-screen windows", window_id))?;

    // Write the screenshot to a temp file.
    let out_path = std::env::temp_dir()
        .join(format!("zwork-share-{}.png", uuid::Uuid::new_v4().simple()))
        .to_string_lossy()
        .to_string();
    // Call get_window_state with vision capture mode to produce the screenshot.
    // IMPORTANT: capture the result — the driver returns "No content produced
    // (neither AX tree nor screenshot succeeded)" as a *successful* result (not
    // as `isError`) when the vision capture fails, which is almost always a
    // missing macOS Screen Recording grant on CuaDriver. `call()` would swallow
    // that into an Ok(Value::String(...)); without inspecting it here we'd
    // surface only the generic "file missing" message below, hiding the real
    // cause from the user.
    let call_result = c
        .call(
            "get_window_state",
            json!({
                "pid": pid,
                "window_id": window_id,
                "capture_mode": "vision",
                "screenshot_out_file": out_path,
            }),
        )
        .await?;
    // cua-driver-rs (Windows/Linux) may ignore screenshot_out_file and returns the PNG inline.
    // 0.73 names the field screenshot_png_b64.
    let inline = ["screenshot_png_base64", "screenshot_png_b64"].iter().find_map(|k| call_result.get(*k).and_then(|v| v.as_str()));
    if let Some(b64) = inline {
        use base64::Engine as _;
        if !std::path::Path::new(&out_path).exists() {
            let png = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
            std::fs::write(&out_path, png).map_err(|e| e.to_string())?;
        }
    }

    // Verify the file exists. If it doesn't, the vision capture failed —
    // surface the driver's own message (plus the Screen Recording hint) instead
    // of a generic "file not found".
    if !std::path::Path::new(&out_path).exists() {
        // `call()` unwraps content[].text into the returned Value; extract it
        // so the error is actionable.
        let result_text = match &call_result {
            Value::String(s) => s.clone(),
            other => other
                .get("content")
                .and_then(|c| c.as_array())
                .and_then(|c| c.first())
                .and_then(|c| c.get("text"))
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .to_string(),
        };
        return Err(if result_text.contains("No content produced") && cfg!(target_os = "macos") {
            "Couldn't capture this window (\"No content produced\"). This \
             almost always means \"zWork Desktop Control\" is missing the macOS \
             screen recording permission; the user turns it on in zWork under \
             Settings → Desktop control, then retry."
                .to_string()
        } else if !result_text.is_empty() {
            format!("desktop control: {result_text}")
        } else {
            "screenshot capture did not produce a file; check the screen \
             recording permission for \"zWork Desktop Control\""
                .to_string()
        });
    }
    Ok(out_path)
}

/// Wait locally (no driver round-trip).
pub async fn wait(seconds: f64) -> Result<ActionResult, String> {
    tokio::time::sleep(std::time::Duration::from_secs_f64(seconds)).await;
    Ok(ActionResult {
        ok: true,
        message: format!("waited {seconds:.1}s"),
        action: "wait".to_string(),
    })
}

/// Last permission read and when it was taken. A read starts a short-lived
/// helper process, so the Settings and onboarding polls (every 2s, sometimes
/// two at once) share one read within this window.
#[cfg(target_os = "macos")]
static STATUS: Mutex<Option<(PermissionStatus, Instant)>> = Mutex::const_new(None);
#[cfg(target_os = "macos")]
const STATUS_TTL: Duration = Duration::from_millis(1500);

/// Did the running helper start before Screen Recording was granted? macOS
/// applies that grant only to processes started after it, so the helper is
/// restarted once the grant shows up, and the user never has to restart zWork.
/// Starts true: a helper left running by an earlier backend is of unknown age.
#[cfg(target_os = "macos")]
static HELPER_LACKS_SCREEN: AtomicBool = AtomicBool::new(true);

/// Is a standalone CuaDriver.app (what zWork used before it shipped its own
/// helper) still installed? macOS keeps its grants under that app's identity,
/// so they don't count for zWork Desktop Control. Only looks; never opens it.
fn old_driver_installed() -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    std::iter::once(std::path::PathBuf::from("/Applications"))
        .chain(home.map(|h| h.join("Applications")))
        .any(|dir| dir.join("CuaDriver.app").exists())
}

fn unavailable(error: impl Into<String>) -> PermissionStatus {
    PermissionStatus {
        driver_ok: false,
        accessibility: false,
        screen_recording: false,
        source: String::new(),
        error: error.into(),
        old_driver: old_driver_installed(),
    }
}

#[cfg(target_os = "macos")]
fn status_from(v: &Value) -> PermissionStatus {
    let flag = |k: &str| v.get(k).and_then(|b| b.as_bool()).unwrap_or(false);
    PermissionStatus {
        driver_ok: true,
        accessibility: flag("accessibility"),
        screen_recording: flag("screen_recording"),
        source: v
            .pointer("/source/responsible_bundle_id")
            .and_then(|s| s.as_str())
            .unwrap_or_default()
            .to_string(),
        error: String::new(),
        old_driver: old_driver_installed(),
    }
}

/// Read the helper's grants as macOS sees them right now. Read-only: shows
/// nothing to the user and never starts the long-running helper, so polling
/// it can't cause a prompt loop.
#[cfg(target_os = "macos")]
async fn read_status(fresh: bool) -> PermissionStatus {
    let mut cache = STATUS.lock().await;
    if let (false, Some((st, at))) = (fresh, cache.as_ref()) {
        if at.elapsed() < STATUS_TTL {
            return st.clone();
        }
    }
    let st = match helper::permission_route(false).await {
        Ok(v) => status_from(&v),
        Err(e) => PermissionStatus { driver_ok: true, ..unavailable(e) },
    };
    *cache = Some((st.clone(), Instant::now()));
    drop(cache);
    if st.screen_recording && HELPER_LACKS_SCREEN.swap(false, Ordering::SeqCst) && helper::daemon_up() {
        tracing::info!("[desktop] Screen Recording is on now; restarting the helper so it applies");
        *CUA.lock().await = None;
        helper::stop_daemon().await;
    }
    st
}

/// Are Accessibility AND Screen Recording granted right now? Lets a desktop
/// tool that just failed tell a real permission gap from an ordinary error.
/// `None` when that can't be told.
pub async fn permissions_granted_live() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        helper::app()?;
        let st = read_status(false).await;
        st.error.is_empty().then_some(st.accessibility && st.screen_recording)
    }
    #[cfg(not(target_os = "macos"))]
    {
        driver_available().then_some(true)
    }
}

/// The desktop-control permissions, as held by "zWork Desktop Control" (the
/// helper app), which is what does the clicking and looking. zWork's own
/// grants don't matter here.
///
/// `prompt: false` only reads (safe to poll). `prompt: true` asks macOS for the
/// first missing permission, Accessibility before Screen Recording: at most one
/// system prompt per call, never on a timer. If the user turned a permission
/// off before, macOS shows nothing; the UI then opens System Settings.
/// Windows and Linux have no such permissions.
pub async fn check_permissions(prompt: bool) -> Result<PermissionStatus, String> {
    #[cfg(target_os = "macos")]
    {
        if helper::app().is_none() {
            return Ok(unavailable("Desktop control isn't included in this copy of zWork."));
        }
        if prompt {
            if let Err(e) = helper::permission_route(true).await {
                return Ok(PermissionStatus { driver_ok: true, ..unavailable(e) });
            }
            return Ok(read_status(true).await);
        }
        Ok(read_status(false).await)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = prompt;
        let ok = driver_available();
        Ok(PermissionStatus {
            driver_ok: ok,
            accessibility: ok,
            screen_recording: ok,
            ..unavailable(if ok { "" } else { "Desktop control isn't included in this copy of zWork." })
        })
    }
}

/// Read an app's display name from a `list_apps` entry, checking the likely
/// field names defensively (driver shape not guaranteed at write time).
fn app_name_of(a: &Value) -> String {
    a.get("name")
        .or_else(|| a.get("display_name"))
        .or_else(|| a.get("bundle_name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_actions_carry_the_capture_snapshot() {
        let mut p = json!({ "pid": 1 });
        add_element(&mut p, 4, 77, &Some(json!("s0a1b2c3d")));
        assert_eq!(p, json!({ "pid": 1, "element_index": 4, "window_id": 77, "snapshot_id": "s0a1b2c3d" }));
        let mut q = json!({ "pid": 1 });
        add_element(&mut q, 4, 0, &None);
        assert_eq!(q, json!({ "pid": 1, "element_index": 4 }));
    }

    #[test]
    fn counts_and_caps_both_drivers_tree_formats() {
        let rust = "- Window \"Untitled - Notepad\"\n  - [0] Document \"Text editor\" [actions=[set_value]]\n  - [1] Button \"Close\"\n  - Text \"[draft] notes\"\n";
        let swift = "- AXWindow\n  - AXButton [element_index 0]\n  - AXButton [element_index 1]\n";
        assert_eq!((count_elements(rust), count_elements(swift)), (2, 2));
        let (head, truncated) = truncate_tree(rust, 1);
        assert!(truncated && head.contains("[0] Document") && !head.contains("[1] Button") && head.contains("1 more elements"), "{head}");
    }

    #[tokio::test(start_paused = true)]
    async fn an_empty_window_is_read_again_before_giving_up() {
        let empty = "Captured \"notepad\" but its accessibility tree came back empty (0 elements)";
        // (answers in order, the result, how many reads it took)
        for (answers, result, reads) in [
            (vec![Ok(1)], Ok(1), 1),
            (vec![Err(empty), Err(empty), Ok(2)], Ok(2), 3),
            (vec![Err(empty); 9], Err(empty), 4),
            (vec![Err("no such app"), Ok(3)], Err("no such app"), 1),
        ] {
            let n = std::cell::Cell::new(0);
            let got = look_again(|| {
                let answer = answers[n.replace(n.get() + 1)].map_err(String::from);
                async move { answer }
            })
            .await;
            assert_eq!((got, n.get()), (result.map_err(String::from), reads));
        }
    }

    #[test]
    fn blocks_this_platforms_destructive_combos() {
        let (bad, ok): (&[&str], &[&str]) = if cfg!(target_os = "macos") {
            (&["Shift", "cmd", "backspace"], &["cmd", "l"])
        } else {
            (&["Delete", "shift"], &["ctrl", "l"])
        };
        assert!(blocked_key_combo(bad).is_some());
        assert!(blocked_key_combo(ok).is_none());
    }

    /// Drives the real driver end to end. CI runs it on Windows with
    /// ZWORK_RESOURCES pointing at the driver the release bundles.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore]
    async fn real_driver_drives_notepad() {
        // Each stage is bounded and failures return instead of panicking, so the
        // driver is torn down and a hang names itself instead of eating the CI job.
        async fn step<T, E: std::fmt::Display>(name: &str, f: impl std::future::Future<Output = Result<T, E>>) -> Result<T, String> {
            eprintln!("-> {name}");
            match tokio::time::timeout(std::time::Duration::from_secs(60), f).await {
                Ok(r) => r.map_err(|e| format!("{name}: {e}")),
                Err(_) => Err(format!("{name} hung for 60s")),
            }
        }
        assert!(driver_available(), "driver not found: {}", McpClient::find_cua_binary());
        let run = async {
            let perms = step("check_permissions", check_permissions(true)).await?;
            if !perms.driver_ok {
                return Err(perms.error);
            }
            step("launch_app", launch_app("notepad")).await?;
            step("wait", wait(2.0)).await?;
            let cap = step("capture", capture(Some("notepad"))).await?;
            if cap.element_count == 0 {
                return Err(format!("empty tree: {}", cap.tree_markdown));
            }
            // Quick control reads the same window; on drivers that send elements,
            // each one carries a frame for the pointer ring.
            let (pc, raw) = step("capture_elements", capture_elements("notepad")).await?;
            let els = crate::pilot::read_elements(&pc.tree_markdown, &raw);
            let framed = els.iter().filter(|e| e.frame.is_some()).count();
            eprintln!("quick control read {} elements, {framed} with frames", els.len());
            if els.is_empty() {
                return Err(format!("quick control read nothing: {}", pc.tree_markdown));
            }
            if !raw.is_empty() && framed == 0 {
                return Err("the driver sent elements without frames".into());
            }
            step("type_text", type_text("hello from zWork", None, Some("notepad"))).await?;
            let wins = step("list_on_screen_windows", list_on_screen_windows()).await?;
            let id = wins
                .iter()
                .find_map(|w| w.get("window_id").or_else(|| w.get("id")).and_then(|v| v.as_i64()))
                .ok_or("no on-screen windows")?;
            let png = step("capture_window_screenshot", capture_window_screenshot(id)).await?;
            match std::fs::metadata(&png) {
                Ok(m) if m.len() > 0 => Ok(()),
                other => Err(format!("screenshot {png:?}: {other:?}")),
            }
        };
        let result = run.await;
        teardown_driver().await;
        result.unwrap();
    }
}
