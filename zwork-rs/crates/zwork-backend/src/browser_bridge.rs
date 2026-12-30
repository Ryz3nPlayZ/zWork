// Embedded zbctl WebSocket bridge.
// Replaces the external Python zbctl daemon. The Chrome extension connects
// directly to zWork's backend at ws://127.0.0.1:8787/ws.
//
// Protocol:
//   Agent calls browser_* tools → internal command queue → WS to extension
//   Extension responds with {id: "cmd_N", ok: true/false, ...}
//   Response resolves the pending future → returned to agent as tool result.

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;
use tokio::sync::{mpsc, oneshot, Mutex};

/// A command sent to the browser extension.
struct BridgeState {
    /// Sender to the active extension WebSocket (if connected).
    ws_tx: Option<mpsc::UnboundedSender<String>>,
    /// Monotonic id of the connection that owns `ws_tx`. Used so a stale
    /// disconnect (an old socket closing after a newer one took over) doesn't
    /// clobber the live connection.
    ws_conn_id: u64,
    /// Pending commands waiting for extension responses.
    pending: HashMap<String, oneshot::Sender<Value>>,
    /// Command counter for generating cmd_N IDs.
    counter: u64,
    /// Connection counter for generating ws conn ids.
    conn_counter: u64,
    /// Version the live extension reported (`?v=`). None for builds before 0.8.1.
    ext_version: Option<String>,
    /// Where updating an out-of-date extension stands (see `auto_update`).
    update: Option<Update>,
    /// The outdated version we last told to reload, and whether it agreed.
    /// One try per version, so a copy that reloads into the same old files doesn't loop.
    tried: Option<(Option<String>, bool)>,
}

/// What happened when zWork told an out-of-date extension to update itself.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Update {
    /// Told to reload; waiting for it to come back (since this moment).
    Updating(std::time::Instant),
    /// It can't update itself (a copy from before self-update): one reload by hand.
    Manual,
    /// It reloaded but came back just as old: Chrome loads it from another folder.
    OtherCopy,
}

/// How long an extension gets to reload and reconnect before we stop saying "updating".
const UPDATE_WINDOW: std::time::Duration = std::time::Duration::from_secs(20);

fn bridge() -> &'static Mutex<BridgeState> {
    static BRIDGE: OnceLock<Mutex<BridgeState>> = OnceLock::new();
    BRIDGE.get_or_init(|| {
        Mutex::new(BridgeState {
            ws_tx: None,
            ws_conn_id: 0,
            pending: HashMap::new(),
            counter: 0,
            conn_counter: 0,
            ext_version: None,
            update: None,
            tried: None,
        })
    })
}

/// Whether a browser extension WebSocket is currently connected. Polled by the
/// Settings UI so the user can see live connection state (the most common
/// source of "is browser control even working?" confusion).
pub async fn extension_connected() -> bool {
    bridge().lock().await.ws_tx.is_some()
}

/// The connected extension's version, or None when nothing is connected or it
/// is too old to say. Outer None = not connected.
pub async fn extension_version() -> Option<Option<String>> {
    let state = bridge().lock().await;
    state.ws_tx.as_ref().map(|_| state.ext_version.clone())
}

/// Where updating an out-of-date extension stands, for Settings:
/// "updating", "manual" (one reload by hand), "other_copy" (Chrome loads
/// another folder), or None when there's nothing to say.
pub async fn update_state() -> Option<&'static str> {
    let state = bridge().lock().await;
    let connected = state.ws_tx.is_some();
    match state.update? {
        Update::Updating(at) if at.elapsed() < UPDATE_WINDOW => Some("updating"),
        // It agreed to reload but never came back changed: treat as by hand.
        Update::Updating(_) => connected.then_some("manual"),
        Update::Manual => connected.then_some("manual"),
        Update::OtherCopy => connected.then_some("other_copy"),
    }
}

/// What to do about an extension that just connected with `version`, given
/// what was tried before. Some(update) is settled; None means ask it to reload.
fn on_connect(version: &Option<String>, tried: &Option<(Option<String>, bool)>) -> Result<Option<Update>, ()> {
    if !extension_outdated(version.as_deref()) {
        return Ok(None);
    }
    match tried {
        // Back just as old after a reload (ours, or one by hand after ours failed;
        // a Chrome restart also reloads from disk): Chrome loads another folder.
        Some((v, _)) if v == version => Ok(Some(Update::OtherCopy)),
        _ => Err(()),
    }
}

/// Tells an out-of-date extension to reload, after making sure the folder
/// zWork keeps for Chrome holds the new files. A copy that knows the command
/// restarts and reconnects with the new version; an older one says it doesn't
/// know it, and Settings asks for one reload by hand.
async fn auto_update(conn_id: u64, version: Option<String>) {
    crate::extension_pair::refreshed().await;
    if bridge().lock().await.ws_conn_id != conn_id {
        return; // a newer connection took over
    }
    let ok = send_command("reload", Value::Object(Default::default())).await.is_ok();
    tracing::info!("[browser-bridge] asked extension {:?} to update: ok={}", version, ok);
    let mut state = bridge().lock().await;
    state.tried = Some((version, ok));
    if state.ws_conn_id == conn_id {
        state.update = Some(if ok { Update::Updating(std::time::Instant::now()) } else { Update::Manual });
    }
}

/// A connected extension is out of date when it is older than the app. One
/// newer than the app is not. Copies from before 0.8.1 send no version, so they
/// count as out of date; so does a version we can't read.
pub fn extension_outdated(version: Option<&str>) -> bool {
    fn parts(v: &str) -> Option<Vec<u64>> {
        v.split('.').map(|n| n.parse().ok()).collect()
    }
    match (version.and_then(parts), parts(env!("CARGO_PKG_VERSION"))) {
        (Some(ext), Some(app)) => ext < app,
        _ => true,
    }
}

/// Send a command to the browser extension and wait for the response.
/// This is the internal dispatch used by zbctl.rs instead of HTTP POST.
pub async fn send_command(action: &str, params: Value) -> Result<String, String> {
    let (tx, rx) = oneshot::channel();

    let (id, ws_tx) = {
        let mut state = bridge().lock().await;
        state.counter += 1;
        let id = format!("cmd_{}", state.counter);
        state.pending.insert(id.clone(), tx);

        let ws_tx = state.ws_tx.clone()
            .ok_or_else(|| "No browser extension is currently connected. browser_* tools are unavailable. If the task requires browsing Chrome, tell the user to open Chrome with the zWork extension, click its button in the toolbar, and if it asks, type the code from zWork Settings > Computer access.".to_string())?;

        (id, ws_tx)
    };

    // Build the command message
    let cmd = serde_json::json!({
        "id": id,
        "action": action,
        "params": params,
    });

    // Send to extension via WebSocket
    let cmd_str = serde_json::to_string(&cmd)
        .map_err(|e| format!("Serialization error: {}", e))?;

    if ws_tx.send(cmd_str).is_err() {
        // The extension channel is gone (it disconnected between us grabbing
        // the sender and sending). Drop the pending entry so it isn't leaked
        // until the timeout fires.
        let mut state = bridge().lock().await;
        state.pending.remove(&id);
        return Err("Browser extension disconnected before the command was sent.".to_string());
    }

    // Wait for response (10s timeout)
    match tokio::time::timeout(std::time::Duration::from_secs(10), rx).await {
        Ok(Ok(response)) => {
            // Check if response indicates error
            if response.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                let error = response.get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown error");
                Err(error.to_string())
            } else {
                Ok(serde_json::to_string(&response)
                    .unwrap_or_else(|_| "{}".to_string()))
            }
        }
        Ok(Err(_)) => Err("Internal error: command response channel closed".to_string()),
        Err(_) => {
            // Timeout — clean up pending entry
            let mut state = bridge().lock().await;
            state.pending.remove(&id);
            Err("Timeout waiting for extension response".to_string())
        }
    }
}

/// Axum WebSocket handler for the Chrome extension connection.
/// Mount at: GET /ws
pub async fn ws_handler(
    ws: axum::extract::ws::WebSocketUpgrade,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> impl axum::response::IntoResponse {
    let version = q.get("v").cloned();
    ws.on_upgrade(move |socket| handle_ws_connection(socket, version))
}

async fn handle_ws_connection(socket: WebSocket, version: Option<String>) {
    let (ws_tx, mut ws_rx) = mpsc::unbounded_channel::<String>();

    // Register this connection as the active one and stamp it with a unique
    // id so a later disconnect can tell whether it still owns the bridge.
    let conn_id = {
        let mut state = bridge().lock().await;
        state.conn_counter += 1;
        state.ws_conn_id = state.conn_counter;
        state.ws_tx = Some(ws_tx);
        state.ext_version = version.clone();
        match on_connect(&version, &state.tried) {
            Ok(update) => {
                state.update = update;
                if update.is_none() {
                    state.tried = None;
                }
            }
            Err(()) => {
                state.update = Some(Update::Updating(std::time::Instant::now()));
                tokio::spawn(auto_update(state.conn_counter, version));
            }
        }
        state.ws_conn_id
    };

    tracing::info!("[browser-bridge] extension connected (conn={})", conn_id);

    // Spawn a task to forward outgoing messages to the WebSocket
    let (mut ws_sender, mut ws_receiver) = socket.split();

    let send_task = tokio::spawn(async move {
        while let Some(msg) = ws_rx.recv().await {
            if ws_sender.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });

    // Read incoming messages from the extension
    while let Some(Ok(msg)) = ws_receiver.next().await {
        if let Message::Text(text) = msg {
            if let Ok(payload) = serde_json::from_str::<Value>(&text) {
                let msg_id = payload.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());

                // If this is a response to a pending command, resolve it
                let is_settled = payload.get("type").and_then(|v| v.as_str()) == Some("settled");

                if let Some(ref id) = msg_id {
                    let mut state = bridge().lock().await;
                    if let Some(tx) = state.pending.remove(id) {
                        let _ = tx.send(payload.clone());
                    }
                }

                // Push events (settled snapshots) are logged
                if is_settled {
                    tracing::debug!(
                        "[browser-bridge] page settled: {}",
                        payload.get("url").and_then(|v| v.as_str()).unwrap_or("?")
                    );
                }
            }
        } else if let Message::Close(_) = msg {
            break;
        }
    }

    // Cleanup: only tear down the bridge if this connection still owns it.
    // A newer connection may have already taken over (e.g. the extension
    // reconnected before the old socket fully closed); in that case we leave
    // the live connection and its pending commands untouched.
    send_task.abort();
    let still_owner = {
        let mut state = bridge().lock().await;
        if state.ws_conn_id == conn_id {
            state.ws_tx = None;
            state.ext_version = None;
            // Fail any commands still waiting on this (now-dead) connection.
            for (_, tx) in state.pending.drain() {
                let _ = tx.send(serde_json::json!({
                    "ok": false,
                    "error": "Browser extension disconnected"
                }));
            }
            true
        } else {
            false
        }
    };

    tracing::info!(
        "[browser-bridge] extension disconnected (conn={}, released={})",
        conn_id, still_owner
    );
}

#[cfg(test)]
mod tests {
    use super::{extension_outdated, on_connect, Update};

    #[test]
    fn an_old_extension_is_told_to_reload_once_per_version() {
        let old = Some("0.4.0".to_string());
        let current = Some(env!("CARGO_PKG_VERSION").to_string());
        // First sight of an old copy: ask it to reload.
        assert_eq!(on_connect(&old, &None), Err(()));
        // It reloaded and came back just as old: Chrome loads another folder.
        assert_eq!(on_connect(&old, &Some((old.clone(), true))), Ok(Some(Update::OtherCopy)));
        // It couldn't reload itself, then came back just as old after a reload by hand.
        assert_eq!(on_connect(&old, &Some((old.clone(), false))), Ok(Some(Update::OtherCopy)));
        // Another old version (say, reloaded by hand into a newer old copy) gets its own try.
        assert_eq!(on_connect(&Some("0.5.0".into()), &Some((old.clone(), true))), Err(()));
        // Up to date: nothing to say.
        assert_eq!(on_connect(&current, &Some((old, true))), Ok(None));
    }

    #[test]
    fn extension_is_outdated_only_when_older_than_the_app() {
        assert!(!extension_outdated(Some(env!("CARGO_PKG_VERSION"))));
        assert!(extension_outdated(Some("0.4.0")));
        assert!(!extension_outdated(Some("99.0.0")));
        assert!(extension_outdated(Some("beta")));
        // Copies from before 0.8.1 don't send a version at all.
        assert!(extension_outdated(None));
    }
}
