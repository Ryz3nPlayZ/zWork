//! End to end against a local stand-in for Google: the browser sign-in
//! (loopback redirect, PKCE, token exchange), the first full pull, then an
//! incremental sync from Gmail's change history.

use super::*;
use axum::{extract::State, routing::{get, post}, Router};
use base64::Engine;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Mock {
    /// Message id → (thread id, labels, subject).
    messages: Vec<(String, String, Vec<String>, String)>,
    history: Value,
    token_calls: usize,
    verifier_seen: bool,
}

type Shared = Arc<Mutex<Mock>>;

fn b64(s: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s)
}

async fn token(State(m): State<Shared>, body: String) -> Json<Value> {
    let mut m = m.lock().unwrap();
    m.token_calls += 1;
    if body.contains("code_verifier=") && body.contains("grant_type=authorization_code") {
        m.verifier_seen = true;
    }
    Json(json!({ "access_token": "at-1", "refresh_token": "rt-1", "expires_in": 3600 }))
}

async fn profile() -> Json<Value> {
    Json(json!({ "emailAddress": "me@example.com", "historyId": "100" }))
}

async fn list(State(m): State<Shared>) -> Json<Value> {
    let m = m.lock().unwrap();
    let msgs: Vec<Value> = m.messages.iter().map(|(id, t, _, _)| json!({ "id": id, "threadId": t })).collect();
    Json(json!({ "messages": msgs }))
}

async fn message(State(m): State<Shared>, axum::extract::Path(id): axum::extract::Path<String>) -> axum::response::Response {
    let m = m.lock().unwrap();
    let Some((id, thread, labels, subject)) = m.messages.iter().find(|x| x.0 == id).cloned() else {
        return (axum::http::StatusCode::NOT_FOUND, "gone").into_response();
    };
    let now = chrono::Utc::now().timestamp_millis();
    Json(json!({
        "id": id, "threadId": thread, "labelIds": labels, "internalDate": now.to_string(), "snippet": subject,
        "payload": { "mimeType": "text/plain", "headers": [
            { "name": "From", "value": "Ana <ana@acme.com>" },
            { "name": "To", "value": "me@example.com" },
            { "name": "Subject", "value": subject }
        ], "body": { "data": b64(&format!("Body of {subject}")) } }
    }))
    .into_response()
}

async fn history(State(m): State<Shared>) -> Json<Value> {
    Json(m.lock().unwrap().history.clone())
}

async fn serve(state: Shared) -> String {
    let app = Router::new()
        .route("/token", post(token))
        .route("/gmail/profile", get(profile))
        .route("/gmail/messages", get(list))
        .route("/gmail/messages/:id", get(message))
        .route("/gmail/history", get(history))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test]
async fn sign_in_then_full_and_incremental_sync() {
    let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prev_home = std::env::var_os("ZWORK_HOME");
    let home = std::env::temp_dir().join(format!("zwork-mail-e2e-{}", uuid::Uuid::new_v4()));
    std::env::set_var("ZWORK_HOME", &home);

    let mock: Shared = Arc::new(Mutex::new(Mock::default()));
    {
        let mut m = mock.lock().unwrap();
        m.messages = vec![
            ("m1".into(), "t1".into(), vec!["INBOX".into(), "UNREAD".into()], "Contract draft".into()),
            ("m2".into(), "t2".into(), vec!["INBOX".into()], "Lunch?".into()),
            ("d1".into(), "t3".into(), vec!["DRAFT".into()], "Unsent draft".into()),
        ];
    }
    let base = serve(mock.clone()).await;
    std::env::set_var("ZWORK_GMAIL_API_BASE", format!("{base}/gmail"));
    std::env::set_var("ZWORK_GOOGLE_TOKEN_URL", format!("{base}/token"));
    std::env::set_var("ZWORK_GOOGLE_AUTH_URL", format!("{base}/auth"));
    std::env::set_var("ZWORK_GOOGLE_REVOKE_URL", format!("{base}/token"));
    std::env::set_var("ZWORK_GOOGLE_CLIENT_ID", "test-client.apps.googleusercontent.com");

    // ── Sign in: open the consent URL's redirect the way Google would. ──
    assert!(!is_connected());
    let url = auth::start_connect().await.expect("consent url");
    let url = reqwest::Url::parse(&url).unwrap();
    let q: std::collections::HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(q["scope"], auth::SCOPE);
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["access_type"], "offline");
    let redirect = &q["redirect_uri"];
    assert!(redirect.starts_with("http://127.0.0.1:"));

    // A stray request first (browsers ask for a favicon).
    let client = reqwest::Client::new();
    assert_eq!(client.get(format!("{redirect}/favicon.ico")).send().await.unwrap().status(), 404);
    let page = client
        .get(format!("{redirect}/?code=abc&state={}&scope={}", q["state"], auth::SCOPE))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("signed in"), "{page}");
    for _ in 0..50 {
        if matches!(auth::connect_state(), auth::ConnectState::Done { .. }) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(matches!(auth::connect_state(), auth::ConnectState::Done { ref email } if email == "me@example.com"));
    assert!(mock.lock().unwrap().verifier_seen, "the code exchange carries the PKCE verifier");
    assert!(is_connected());
    assert_eq!(account_email().as_deref(), Some("me@example.com"));

    // ── Full sync (the one the sign-in kicked off may already have run). ──
    let _ = sync::sync_once().await.unwrap();
    for _ in 0..50 {
        if store::count() == 2 && !sync::status().running {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(store::count(), 2, "drafts stay out of the cache");
    assert_eq!(store::meta_get("history_id").as_deref(), Some("100"));
    assert_eq!(store::get("m1").unwrap().body, "Body of Contract draft");

    // ── Incremental: one new message, one deleted, one read. ──
    {
        let mut m = mock.lock().unwrap();
        m.messages.push(("m3".into(), "t1".into(), vec!["INBOX".into()], "Re: Contract draft".into()));
        m.history = json!({
            "historyId": "150",
            "history": [
                { "messagesAdded": [{ "message": { "id": "m3", "threadId": "t1" } }] },
                { "messagesDeleted": [{ "message": { "id": "m2" } }] },
                { "labelsRemoved": [{ "message": { "id": "m1", "labelIds": ["INBOX"] }, "labelIds": ["UNREAD"] }] }
            ]
        });
    }
    assert_eq!(sync::sync_once().await.unwrap(), 1);
    assert_eq!(store::meta_get("history_id").as_deref(), Some("150"));
    assert!(!store::has("m2"));
    assert!(!store::get("m1").unwrap().unread());
    assert_eq!(store::thread("t1").len(), 2);

    // ── The agent's tools read the same cache. ──
    let found = run_search_tool(&json!({ "query": "contract" })).unwrap();
    assert!(found.contains("thread t1"), "{found}");
    let read = run_read_tool(&json!({ "thread_id": "t1" })).unwrap();
    assert!(read.contains("Body of Re: Contract draft"), "{read}");
    assert!(prompt_block().contains("me@example.com"));

    // ── Clear pauses the cache; disconnect forgets the account. ──
    let _ = clear_handler().await;
    assert_eq!(store::count(), 0);
    assert!(auth::account().unwrap().paused);
    let _ = disconnect_handler().await;
    assert!(!is_connected());
    assert!(run_search_tool(&json!({})).is_err());

    for key in ["ZWORK_GMAIL_API_BASE", "ZWORK_GOOGLE_TOKEN_URL", "ZWORK_GOOGLE_AUTH_URL", "ZWORK_GOOGLE_REVOKE_URL", "ZWORK_GOOGLE_CLIENT_ID"] {
        std::env::remove_var(key);
    }
    let _ = std::fs::remove_dir_all(&home);
    match prev_home {
        Some(p) => std::env::set_var("ZWORK_HOME", p),
        None => std::env::remove_var("ZWORK_HOME"),
    }
}

/// Disconnecting the Google sign-in while Gmail is also connected in
/// Connected apps: the sign-in goes, the connection's mailbox stays paused
/// (it would sync right back in otherwise), and the cache is empty. When
/// zWork Cloud can't be asked, the mailbox is still noted as paused.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn disconnecting_with_both_routes_leaves_the_connection_paused() {
    let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prev_home = std::env::var_os("ZWORK_HOME");
    let home = std::env::temp_dir().join(format!("zwork-mail-both-{}", uuid::Uuid::new_v4()));
    std::env::set_var("ZWORK_HOME", &home);
    // Nothing listens here, so the revoke call and zWork Cloud both fail fast.
    std::env::set_var("ZWORK_GOOGLE_REVOKE_URL", "http://127.0.0.1:9/revoke");
    std::env::set_var("ZWORK_CLOUD_API_BASE", "http://127.0.0.1:9");
    let sign_in = || {
        crate::secretstore::set_api_key(auth::REFRESH_TOKEN_KEY, "rt-test");
        auth::save_account(&auth::Account { email: "me@example.com".into(), ..Default::default() });
    };

    // Both routes set up and syncing.
    sign_in();
    connector::pause_before_sign_out("me@example.com", Some(true));
    connector::update_account(|a| a.paused = false);
    let _ = disconnect_handler().await;
    assert!(auth::account().is_none(), "signed out");
    assert!(connector::account().expect("kept").paused, "the connection's mailbox waits for Sync now");
    assert_eq!(store::count(), 0);

    // Signed in only, Connected apps set up, zWork Cloud unreachable.
    connector::forget();
    let mut s = crate::settings::Settings::default();
    s.api_keys.insert("zwork_router".into(), "test-only".into());
    crate::settings::save(&mut s);
    connector::remember(&json!({})); // "couldn't ask", without waiting a minute
    sign_in();
    let _ = disconnect_handler().await;
    assert!(auth::account().is_none());
    let a = connector::account().expect("noted");
    assert!(a.paused);
    assert_eq!(a.email, "me@example.com");

    for key in ["ZWORK_GOOGLE_REVOKE_URL", "ZWORK_CLOUD_API_BASE"] {
        std::env::remove_var(key);
    }
    let _ = std::fs::remove_dir_all(&home);
    match prev_home {
        Some(p) => std::env::set_var("ZWORK_HOME", p),
        None => std::env::remove_var("ZWORK_HOME"),
    }
}

/// While Mail is hidden from the shipped app, a Gmail that is still saved on
/// disk gives the agent no mail tools or prompt, and no email-arrival jobs run.
#[test]
fn hidden_mail_gives_the_agent_nothing_even_with_a_saved_account() {
    let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prev_home = std::env::var_os("ZWORK_HOME");
    let home = std::env::temp_dir().join(format!("zwork-mail-hidden-{}", uuid::Uuid::new_v4()));
    std::env::set_var("ZWORK_HOME", &home);
    connector::save(&auth::Account { email: "me@example.com".into(), connected_at: 1, ..Default::default() });
    let names = |schemas: Vec<serde_json::Value>| -> Vec<String> {
        schemas.iter().filter_map(|s| s["name"].as_str().map(str::to_string)).collect()
    };

    // On (what tests of the mail code run with): the account is used.
    assert!(is_connected() && prompt_block().contains("me@example.com"));
    assert!(names(crate::tools::get_tool_schemas(false)).contains(&"search_mail".to_string()));

    // Shown again when the test ends, even if an assert fails.
    struct Shown;
    impl Drop for Shown {
        fn drop(&mut self) {
            TEST_HIDDEN.with(|h| h.set(false));
        }
    }
    let _shown = Shown;
    TEST_HIDDEN.with(|h| h.set(true));
    assert!(account().is_some(), "the saved account is left alone");
    assert!(!is_connected());
    assert_eq!(account_email(), None);
    assert_eq!(prompt_block(), "");
    let tools = names(crate::tools::get_tool_schemas(false));
    assert!(!tools.contains(&"search_mail".to_string()) && !tools.contains(&"read_mail".to_string()), "{tools:?}");
    let schedule = crate::tools::get_tool_schemas(false).into_iter().find(|s| s["name"] == "manage_schedules").unwrap();
    assert!(!schedule["description"].as_str().unwrap().contains("email"), "the schedule tool still talks about email jobs");

    // The same rules reach the app's status and the schedule tool.
    assert_eq!(status_json()["connected"], false);
    assert!(crate::schedulestore::check_email_trigger_allowed().is_err());
    let trigger = schedule["parameters"]["properties"]["trigger_type"]["enum"].clone();
    assert_eq!(trigger, serde_json::json!(["time"]));
    TEST_HIDDEN.with(|h| h.set(false));
    assert!(crate::schedulestore::check_email_trigger_allowed().is_ok());

    match prev_home {
        Some(p) => std::env::set_var("ZWORK_HOME", p),
        None => std::env::remove_var("ZWORK_HOME"),
    }
    let _ = std::fs::remove_dir_all(&home);
}
