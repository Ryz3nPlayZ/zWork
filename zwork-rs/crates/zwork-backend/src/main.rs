use axum::{
    extract::{DefaultBodyLimit, Request, State},
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::Response,
    routing::{get, post, put, patch, delete},
    Router,
};
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, AllowPrivateNetwork, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::info;

/// Maximum accepted HTTP request body size.
///
/// Axum's `Json` extractor rejects bodies larger than 2 MB by default. Image
/// uploads are base64-encoded (≈33% overhead), so even a modest phone photo or
/// screenshot exceeds that and the upload endpoint returned HTTP 413 — which
/// surfaced to the user as "images can't be uploaded" (the attachment was
/// silently dropped before ever reaching the agent). 100 MB comfortably covers
/// large photos, screenshots, and PDFs while still bounding the server.
const MAX_BODY_BYTES: usize = 100 * 1024 * 1024;

/// Rejects any request without a matching `x-zwork-token` header.
///
/// The sidecar binds 127.0.0.1 but is reachable by any local process — and,
/// via browser requests to loopback, potentially by arbitrary websites. The
/// per-run token is minted by the Tauri host at launch, passed to this process
/// as `ZWORK_SIDECAR_TOKEN`, and only the desktop frontend can read it (via
/// the `get_sidecar_token` Tauri command). This blocks drive-by localhost RCE
/// against endpoints like /api/run-python.
///
/// The Chrome extension can't learn the per-run token, so it pairs once
/// (extension_pair.rs) and uses its key instead: on `/ws` and on the chat
/// routes its side panel calls. Every other endpoint still requires the token.
async fn require_sidecar_token(
    State(expected): State<Arc<String>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    // In a block so no borrow of `req` (not Sync) lives across the await below.
    let allowed = {
        let path = req.uri().path();
        let header = |name: &str| req.headers().get(name).and_then(|v| v.to_str().ok());
        if path == "/api/extension/pair"
            || (req.method() == axum::http::Method::GET && (widgets::is_page_route(path) || fileopen::is_html_page_route(path)))
        {
            true
        } else if path == "/ws" {
            // The extension can't set headers on a WebSocket, so its key rides in the query.
            let key = req.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("key=")));
            extension_pair::key_ok(key)
        } else {
            header("x-zwork-token") == Some(expected.as_str())
                || (extension_pair::panel_route(path) && extension_pair::key_ok(header("x-zwork-ext-key")))
        }
    };
    if allowed {
        Ok(next.run(req).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn cors_layer() -> CorsLayer {
    // Only the Tauri webview and the zbctl Chrome extension may talk to this
    // loopback server from a browser context. `allow_private_network` lets
    // the extension (chrome-extension:// origin) reach us: modern Chrome
    // blocks cross-context requests to private/loopback addresses (Private
    // Network Access) unless the preflight echoes this header back.
    // ZWORK_DEV_ORIGIN is set only by a debug (`tauri dev`) host, whose
    // webview is served by Vite.
    let dev_origin = std::env::var("ZWORK_DEV_ORIGIN").ok().filter(|o| !o.is_empty());
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin: &HeaderValue, _| {
            let Ok(origin) = origin.to_str() else {
                return false;
            };
            matches!(
                origin,
                "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost"
            ) || origin.starts_with("chrome-extension://")
                || dev_origin.as_deref() == Some(origin)
        }))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static("x-zwork-token"),
            HeaderName::from_static("x-zwork-app-version"),
            HeaderName::from_static("x-zwork-os"),
            HeaderName::from_static("x-zwork-run-id"),
            HeaderName::from_static("x-zwork-chat-id"),
            HeaderName::from_static("x-zwork-project-id"),
            HeaderName::from_static("x-zwork-ext-key"),
        ])
        .allow_private_network(AllowPrivateNetwork::yes())
}

mod page_picture;
mod paths;
mod http_body;
mod sync_util;
mod crash;
mod secretstore;
mod settings;
mod chatstore;
mod spend;
mod sqlite_schema;
mod artifact_tool;
mod cards;
mod chat_organizer;
mod motes;
mod skills;
mod skills_store;
mod commands;
mod academic;
mod watchdog;
mod tools;
mod agent;
mod harness;
mod taskstore;
mod schedulestore;
mod crewgroup;
mod crewstore;
mod finance;
mod inboxstore;
mod scheduler;
mod email_triggers;
mod server;
mod direct;
mod chatgpt;
mod acp;
mod cua;
mod pilot;
mod zbctl;
mod browser_bridge;
mod browser_scope;
mod extension_pair;
mod memory;
mod lessons;
mod telegram;
mod connectors;
mod deploy;
mod office;
mod runtime;
mod fileopen;
mod logs_report;
mod error_reports;
mod mail;
mod meetings;
mod dictation;
mod notes;
mod widgets;
mod today;
mod rooms;

fn main() {
    // Before the runtime starts threads: `set_var` is only sound while the
    // process is single-threaded.
    paths::hydrate_path();
    paths::settle_cwd();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to start the async runtime")
        .block_on(run());
}

async fn run() {
    // Install the crash-capturing panic hook BEFORE anything else so a panic
    // during setup is captured to ~/.zwork/logs/crashes.jsonl.
    crash::install();

    // Initialize logging. RUST_LOG wins; otherwise log this crate at info so
    // backend.log (the Tauri host captures our stdout) shows startup and
    // warnings instead of only errors. No ANSI colour when stdout is a pipe.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,rwork_backend=info,harness=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        // On by default, it reports a failed log line on stderr, and when the app
        // is gone that fails too: a panic, in the middle of someone's reply.
        .log_internal_errors(false)
        .init();

    let host = std::env::var("ZWORK_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port = std::env::var("ZWORK_PORT")
        .unwrap_or_else(|_| "8787".to_string())
        .parse::<u16>()
        .unwrap_or(8787);

    let sidecar_token = match std::env::var("ZWORK_SIDECAR_TOKEN") {
        Ok(token) if !token.trim().is_empty() => Arc::new(token),
        _ => {
            // Dev mode (running the binary directly, outside the Tauri host):
            // mint a throwaway token so the token middleware still runs.
            let generated = uuid::Uuid::new_v4().to_string();
            tracing::warn!(
                "ZWORK_SIDECAR_TOKEN not set; generated a per-run token (dev mode), \
                 so every request will get 401. To call the API by hand, set \
                 ZWORK_SIDECAR_TOKEN yourself and send it as the x-zwork-token header."
            );
            Arc::new(generated)
        }
    };

    let app = Router::new()
        .route("/ws", get(browser_bridge::ws_handler))
        .route("/api/extension/pair-code", get(extension_pair::pair_code))
        .route("/api/extension/folder", get(extension_pair::folder))
        .route("/api/extension/pair", post(extension_pair::pair))
        .route("/api/health", get(server::health))
        .route("/api/desktop/status", get(server::desktop_status))
        .route("/api/desktop/permissions/grant", post(server::desktop_grant))
        .route("/api/desktop/windows", get(server::list_windows))
        .route("/api/desktop/windows/:window_id/screenshot", post(server::capture_window))
        .route("/api/pilot/run", post(pilot::post_run))
        .route("/api/pilot/stop", post(pilot::post_stop))
        .route("/api/pilot/answer", post(pilot::post_answer))
        .route("/api/browser-bridge/status", get(server::browser_bridge_status))
        .route("/api/me", get(server::me))
        .route("/api/providers", get(server::get_providers))
        .route("/api/chatgpt", get(chatgpt::get_status))
        .route("/api/chatgpt/sign-in", post(chatgpt::post_sign_in))
        .route("/api/chatgpt/sign-out", post(chatgpt::post_sign_out))
        .route("/api/other-apps", get(acp::get_apps))
        .route("/api/other-apps/:id", axum::routing::put(acp::put_app))
        .route("/api/other-apps/:id/models", get(acp::get_app_models))
        .route("/api/providers/catalog", get(server::get_provider_catalog))
        .route("/api/providers/catalog/:id", get(server::get_provider_catalog_models))
        .route("/api/settings", get(server::get_settings).put(server::put_settings))
        .route("/api/lessons", get(server::lessons_status).delete(server::lessons_clear))
        .route("/api/chats", get(server::list_chats).post(server::create_chat))
        .route("/api/chats/search", get(server::search_chats))
        .route(
            "/api/chats/:chat_id",
            get(server::get_chat)
                .patch(server::patch_chat)
                .delete(server::delete_chat),
        )
        .route("/api/chats/:chat_id/group/send", post(server::group_send))
        .route("/api/chats/:chat_id/group/stop", post(server::stop_group))
        .route("/api/chats/:chat_id/members", post(server::add_group_member))
        .route("/api/chats/:chat_id/members/:crew_id", delete(server::remove_group_member))
        .route("/api/chats/:chat_id/messages/:message_id", patch(server::patch_message))
        .route("/api/chats/:chat_id/messages/:message_id/truncate", post(server::truncate_message))
        .route("/api/chats/:chat_id/messages/:message_id/rewind", post(server::rewind_message))
        .route("/api/chats/:chat_id/fork", post(server::fork_chat))
        .route("/api/chats/:chat_id/branches", get(server::list_branches))
        .route(
            "/api/chats/:chat_id/branches/:branch_id",
            axum::routing::delete(server::delete_branch).post(server::restore_branch),
        )
        .route("/api/chats/:chat_id/stop", post(server::stop_chat))
        .route("/api/live-replies/save", post(server::save_live_replies))
        .route("/api/chats/:chat_id/run/live", get(server::chat_run_live))
        .route("/api/chats/:chat_id/gates", get(server::list_chat_gates))
        .route("/api/chats/:chat_id/steer", post(server::steer_chat))
        .route("/api/chats/:chat_id/follow-up", post(server::follow_up_chat))
        .route("/api/chats/:chat_id/next-run", post(server::next_run_chat))
        .route("/api/chats/:chat_id/queue", get(server::list_chat_queue))
        .route("/api/chats/:chat_id/queue/mode", put(server::put_chat_queue_mode))
        .route("/api/chats/:chat_id/queue/:entry_id/cancel", post(server::cancel_chat_queue))
        .route("/api/chats/:chat_id/usage", get(server::chat_usage))
        .route("/api/usage/month", get(server::usage_month))
        .route("/api/chats/:chat_id/answer-question", post(server::answer_question))
        .route("/api/chats/:chat_id/cards/:card_id", post(server::answer_card))
        .route("/api/chat/stream", post(server::chat_stream_route))
        .route("/api/chats/:chat_id/gate/:gate_id/approve", post(server::approve_gate))
        .route("/api/chats/:chat_id/gate/:gate_id/reject", post(server::reject_gate))
        .route("/api/onboard/status", get(server::onboard_status))
        .route("/api/onboard/skip", post(server::onboard_skip))
        .route("/api/onboard/complete", post(server::onboard_complete))
        .route("/api/custom-models", get(server::list_custom_models).post(server::upsert_custom_model))
        .route("/api/custom-models/:model_id", delete(server::delete_custom_model))
        .route("/api/skills", get(server::list_skills))
        .route("/api/skills/store/shelf", get(server::skills_store_shelf))
        .route("/api/skills/store/browse", get(server::skills_store_browse))
        .route("/api/skills/store/search", get(server::skills_store_search))
        .route("/api/skills/store/detail", get(server::skills_store_detail))
        .route("/api/skills/store/install", post(server::skills_store_install))
        .route("/api/skills/store/pack/install", post(server::skills_store_install_pack))
        .route("/api/skills/store/pack/progress", get(server::skills_store_pack_progress))
        .route("/api/skills/store/remove", post(server::skills_store_remove))
        .route("/api/commands", get(server::list_commands))
        .route("/api/motes", get(motes::list_handler))
        .route("/api/motes/save", post(motes::save_handler))
        .route("/api/motes/pause", post(motes::pause_handler))
        .route("/api/motes/delete", post(motes::delete_handler))
        .route("/api/motes/parties/save", post(motes::save_party_handler))
        .route("/api/motes/parties/delete", post(motes::delete_party_handler))
        .route("/api/projects", get(server::list_projects).post(server::create_project))
        .route("/api/projects/:project_id", patch(server::update_project).delete(server::delete_project))
        .route("/api/projects/:project_id/context", get(server::get_project_context).put(server::put_project_context))
        .route("/api/projects/:project_id/memory", get(server::get_project_memory).put(server::put_project_memory))
        .route("/api/projects/:project_id/timeline", get(server::get_project_timeline))
        .route("/api/projects/:project_id/files", get(server::list_project_files).post(server::upload_project_files))
        .route("/api/projects/:project_id/files/:filename", delete(server::delete_project_file))
        .route("/api/integrations", get(server::list_integrations))
        .route("/api/composio/status", get(server::composio_status))
        .route("/api/composio/config", post(server::composio_set_config))
        .route("/api/composio/accounts", get(server::composio_accounts))
        .route("/api/composio/connect", post(server::composio_connect))
        .route("/api/composio/disconnect", post(server::composio_disconnect))
        .route("/api/composio/apps", get(server::composio_apps))
        .route("/api/composio/catalog", get(server::composio_catalog))
        .route("/api/ollama/models", post(server::ollama_models))
        .route("/api/ollama/pull", post(server::ollama_pull))
        .route("/api/memory", get(server::get_memory).post(server::add_memory).put(server::update_memory).delete(server::delete_memory))
        .route("/api/user-md", get(server::get_user_md).put(server::put_user_md))
        .route("/api/telemetry/event", post(server::telemetry_event))
        .route("/api/activity-logs", get(server::activity_logs))
        .route("/api/runtime", get(server::runtime_status).post(server::runtime_install))
        .route("/api/mcp/servers", get(server::mcp_servers).post(server::mcp_add))
        .route("/api/mcp/servers/:name", delete(server::mcp_remove))
        .route("/api/mcp/servers/:name/enabled", post(server::mcp_set_enabled))
        .route("/api/mcp/servers/:name/connect", post(server::mcp_connect))
        .route("/api/mcp/tools", get(server::mcp_tools))
        .route("/api/mcp/discover", get(server::mcp_discover))
        .route("/api/mcp/import", post(server::mcp_import))
        .route("/api/tasks", get(server::list_tasks).post(server::create_task_handler))
        .route("/api/tasks/:task_id", patch(server::update_task_handler).delete(server::delete_task_handler))
        .route("/api/tasks/:task_id/column", patch(server::update_task_column_handler))
        .route("/api/events", get(server::list_events).post(server::create_event_handler))
        .route("/api/events/:event_id", delete(server::delete_event_handler))
        .route("/api/finance/quotes", get(finance::quotes_handler))
        .route("/api/finance/chart", get(finance::chart_handler))
        .route("/api/finance/search", get(finance::search_handler))
        .route("/api/finance/news", get(finance::news_handler))
        .route("/api/finance/financials", get(finance::financials_handler))
        .route("/api/finance/watchlist", get(finance::get_watchlist).put(finance::put_watchlist))
        .route("/api/finance/profile", get(finance::nasdaq::profile_handler))
        .route("/api/finance/earnings", get(finance::nasdaq::earnings_handler))
        .route("/api/finance/ownership", get(finance::nasdaq::ownership_handler))
        .route("/api/finance/calendar", get(finance::nasdaq::calendar_handler))
        .route("/api/finance/universe", get(finance::universe::universe_handler))
        .route("/api/finance/statements", get(finance::statements::statements_handler))
        .route("/api/finance/filings", get(finance::statements::filings_handler))
        .route("/api/finance/portfolio", get(finance::portfolio::get_portfolio).put(finance::portfolio::put_portfolio))
        .route("/api/finance/practice", get(finance::portfolio::get_practice))
        .route("/api/finance/practice/order", post(finance::portfolio::place_order))
        .route("/api/finance/practice/order/:id", delete(finance::portfolio::cancel_order))
        .route("/api/finance/practice/reset", post(finance::portfolio::reset_practice))
        .route("/api/finance/alerts", get(finance::portfolio::get_alerts).post(finance::portfolio::post_alert))
        .route("/api/finance/alerts/:id", delete(finance::portfolio::delete_alert))
        .route("/api/crew", get(crewstore::list_crew).post(crewstore::create_crew))
        .route("/api/crew/:id", axum::routing::patch(crewstore::update_crew).delete(crewstore::delete_crew))
        .route("/api/schedules", get(server::list_schedules).post(server::create_schedule))
        .route(
            "/api/schedules/:task_id",
            patch(server::update_schedule).delete(server::delete_schedule),
        )
        .route("/api/schedules/:task_id/run", post(server::run_schedule_now))
        .route("/api/inbox", get(server::list_inbox))
        .route("/api/inbox/all-read", post(server::mark_all_inbox_read))
        .route("/api/inbox/delete", post(server::delete_inbox_items))
        .route("/api/inbox/done", post(server::set_inbox_done))
        .route(
            "/api/inbox/:item_id",
            patch(server::mark_inbox_read).delete(server::delete_inbox_item),
        )
        .route("/api/inbox/:item_id/approve", post(server::approve_inbox_item))
        .route("/api/mail/status", get(mail::status_handler))
        .route("/api/mail/connect", post(mail::connect_handler))
        .route("/api/mail/disconnect", post(mail::disconnect_handler))
        .route("/api/mail/sync", post(mail::sync_handler))
        .route("/api/mail/clear", post(mail::clear_handler))
        .route("/api/mail/messages", get(mail::list_handler))
        .route("/api/mail/threads/:thread_id", get(mail::thread_handler))
        .route("/api/today", get(today::today_handler))
        .route("/api/today/settings", put(today::settings_handler))
        .route("/api/today/waiting/:thread_id/draft", post(today::draft_handler))
        .route("/api/today/waiting/:thread_id/dismiss", post(today::dismiss_handler))
        .route("/api/today/drafts/:item_id", patch(today::edit_draft_handler))
        .route("/api/today/prep", post(today::prep_handler))
        .route("/api/notes", get(notes::list_handler).post(notes::create_handler))
        .route(
            "/api/notes/:note_id",
            get(notes::get_handler).put(notes::update_handler).delete(notes::delete_handler),
        )
        .route("/api/meetings", get(meetings::list_handler))
        .route("/api/meetings/status", get(meetings::status_handler))
        .route("/api/meetings/start", post(meetings::start_handler))
        .route("/api/meetings/model", post(meetings::model_handler))
        .route("/api/meetings/:meeting_id", get(meetings::get_handler).put(meetings::update_handler).delete(meetings::delete_handler))
        .route("/api/meetings/:meeting_id/audio", post(meetings::audio_handler))
        .route("/api/meetings/:meeting_id/stop", post(meetings::stop_handler))
        .route("/api/meetings/:meeting_id/process", post(meetings::process_handler))
        .route("/api/dictation/status", get(dictation::status_handler))
        .route("/api/dictation/warm", post(dictation::warm_handler))
        // a long dictation is a few MB of audio; axum's default cap is 2 MB (about a minute)
        .route(
            "/api/dictation/transcribe",
            post(dictation::transcribe_handler).layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/api/widgets", get(widgets::list_handler))
        .route("/api/widgets/:widget_id", axum::routing::delete(widgets::delete_handler))
        .route("/api/widgets/:widget_id/page", get(widgets::page_handler))
        .route("/api/widgets/:widget_id/state", put(widgets::state_handler))
        .route("/api/uploads", get(server::list_uploads).post(server::upload_files))
        .route("/api/uploads/:filename", get(server::get_upload))
        .route("/api/files/open", post(fileopen::open_file))
        .route("/api/logs/send", post(logs_report::send_logs))
        .route("/api/replies/report", post(logs_report::report_reply))
        .route("/api/errors/render", post(error_reports::render_handler))
        .route("/api/logs/open", post(logs_report::open_log_folder))
        .route("/api/files/stat", post(fileopen::stat_files))
        .route("/api/files/output-image", post(fileopen::output_file))
        .route("/api/page-picture", get(page_picture::get))
        .route("/api/files/page", post(fileopen::html_page_id))
        .route("/api/files/page/:page_id", get(fileopen::html_page))
        .route("/api/files/page/:page_id/", get(fileopen::html_page))
        .route("/api/files/page/:page_id/*path", get(fileopen::html_page_file))
        .route("/api/screenshot", post(server::screenshot))
        .route("/api/run-python", post(server::run_python))
        .route("/api/telegram/send", post(server::telegram_send))
        .route("/api/refactor", post(server::refactor_code))
        .route("/api/scrape", post(server::scrape_url))
        .route("/api/export/docx", post(server::export_docx))
        .route("/api/export/pdf", post(server::export_pdf))
        // Shared group chats with other zWork users (docs/plans/group-chat-with-people.md).
        .merge(rooms::routes())
        // Token gate on every route (with the `/ws` exemption documented on
        // `require_sidecar_token`). Added before the CORS layer so CORS stays
        // outermost and preflight OPTIONS requests are answered without a token.
        .layer(middleware::from_fn_with_state(
            sidecar_token,
            require_sidecar_token,
        ))
        .layer(cors_layer());

    let app = app.layer(
        TraceLayer::new_for_http()
            .make_span_with(tower_http::trace::DefaultMakeSpan::new().level(tracing::Level::INFO))
            .on_response(tower_http::trace::DefaultOnResponse::new().level(tracing::Level::INFO)),
    );

    // Raise the default request body limit so image/PDF uploads (base64-encoded
    // in JSON) aren't rejected with HTTP 413. See `MAX_BODY_BYTES`.
    let app = app.layer(DefaultBodyLimit::max(MAX_BODY_BYTES));

    let addr = format!("{}:{}", host, port);
    info!("rWork Rust Backend -> http://{} (pid={})", addr, std::process::id());

    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!("failed to bind {addr}: {err}");
            std::process::exit(1);
        }
    };
    // Before any background work, which writes to the same files.
    let _folder = match paths::lock_data_folder() {
        Ok(lock) => lock,
        Err(err) => {
            tracing::error!("{err}");
            std::process::exit(1);
        }
    };

    // Idle backstop for the cua-driver daemon. The primary lifecycle is the
    // agent calling desktop_start/end_session explicitly; this safety net tears
    // the daemon down only if a desktop session is left idle past
    // ZWORK_IDLE_TEARDOWN_SECS (default 1800s). See cua::idle_teardown_task.
    tokio::spawn(cua::idle_teardown_task());

    // Scheduled-task runner. Fires user-configured recurring tasks on their
    // schedules (every N min, or daily at HH:MM) and posts findings to the
    // inbox. See scheduler::scheduler_loop.
    tokio::spawn(scheduler::scheduler_loop());
    // Group chats whose last message lost its answer to a restart get a note.
    tokio::spawn(async { tokio::task::spawn_blocking(crewgroup::note_unanswered_all).await.ok(); });
    // After an app update, the Chrome extension folder zWork hands out is brought up to date.
    tokio::task::spawn_blocking(|| { extension_pair::refresh_extension_copy(); });
    tokio::spawn(stall_watch());
    tokio::spawn(memory_watch());

    // On-device Gmail cache (see mail::sync). Mail is hidden from the shipped
    // app for now (see mail::enabled); the mail data already on disk is left alone.
    if mail::enabled() {
        tokio::spawn(mail::sync::sync_loop());
    }

    // Finance: fill practice limit orders and fire price alerts every 15 minutes.
    tokio::spawn(finance::portfolio::watch_loop());

    // Shared group chats: keep linked chats in step with their cloud rooms.
    tokio::spawn(rooms::sync_loop());

    // Provider/model catalog: cached models.dev copy, refreshed daily in the
    // background (the embedded snapshot covers offline and first launch).
    harness::providers::catalog::set_cache_path(paths::home_dir().join("cache").join("models.json"));
    tokio::spawn(harness::providers::catalog::refresh_if_stale());

    // Python + Node for office files, skills and `npx`/`uvx` connectors;
    // a no-op once installed.
    runtime::ensure_in_background();

    // MCP connectors: start configured servers now so the first turn does
    // not wait on `npx` cold starts.
    connectors::mcp::warm_up();

    // Resume-on-restart: scan durable sessions for interrupted runs and
    // drive them to settlement (recovery output persists to chatstore).
    tokio::spawn(agent::harness_turn::resume_interrupted_runs());

    if let Err(err) = axum::serve(listener, app).await {
        harness::tools::background::kill_all();
        tracing::error!("server exited with error: {err}");
        std::process::exit(1);
    }
    harness::tools::background::kill_all();
}

/// Logs when the backend stops ticking for a while, so "the app died" reports
/// can tell a sleeping laptop (wall clock jumped, monotonic didn't) from a
/// blocked runtime (monotonic jumped too) in backend.log.
async fn stall_watch() {
    let (mut mono, mut wall) = (std::time::Instant::now(), std::time::SystemTime::now());
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let m = mono.elapsed().as_secs_f64();
        let w = wall.elapsed().map(|d| d.as_secs_f64()).unwrap_or(m);
        if w - m > 10.0 {
            tracing::info!("[stall] computer was asleep for about {:.0}s", w - m);
        } else if m > 5.0 {
            tracing::warn!("[stall] backend didn't run for {m:.1}s (something blocked it); requests in that window time out");
        }
        (mono, wall) = (std::time::Instant::now(), std::time::SystemTime::now());
    }
}

/// Logs the backend's resident memory every 10 minutes, so a backend that
/// macOS later ends for memory (a SIGKILL with no log of its own) leaves its
/// growth in backend.log. Only a number: no paths, chats or content.
async fn memory_watch() {
    let pid = std::process::id();
    loop {
        if let Some(kb) = resident_kb(pid) {
            tracing::info!("[memory] backend resident memory {} MB", kb / 1024);
        }
        tokio::time::sleep(std::time::Duration::from_secs(600)).await;
    }
}

/// Resident memory of `pid` in KB, from `ps` (macOS and Linux). None on
/// Windows or if `ps` fails.
fn resident_kb(pid: u32) -> Option<u64> {
    if cfg!(windows) {
        return None;
    }
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_rss_kb(&String::from_utf8_lossy(&out.stdout))
}

fn parse_rss_kb(ps_out: &str) -> Option<u64> {
    ps_out.trim().parse().ok()
}

#[cfg(test)]
mod memory_watch_tests {
    use super::*;

    #[test]
    fn parses_ps_rss_output() {
        assert_eq!(parse_rss_kb("  123456\n"), Some(123456));
        assert_eq!(parse_rss_kb(""), None);
        assert_eq!(parse_rss_kb("RSS\n"), None);
    }

    #[cfg(unix)]
    #[test]
    fn reads_own_resident_memory() {
        let kb = resident_kb(std::process::id()).expect("ps reports our memory");
        assert!(kb > 0);
    }
}
