//! Shared group chats ("rooms"): zWork users chatting together, with their crew.
//!
//! The cloud only stores and relays sealed text: the apps encrypt each message end
//! to end with a key the cloud never sees, so `body` is opaque here (and `crew_name`
//! comes inside it; the column stays for older apps). Crew members run on the
//! computer of the person who added them; their finished replies are posted here
//! like anyone's. Plan: docs/plans/group-chat-with-people.md.
//!
//! Every read and write checks membership first. A non-member gets 404, so a
//! room id never confirms that a room exists.

use axum::{
    extract::{Json, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgPool, Row};
use std::sync::OnceLock;
use tokio::sync::{broadcast, mpsc};
use tokio_stream::{wrappers::ReceiverStream, StreamExt};
use uuid::Uuid;

use super::{ensure_gateway_access, resolve_app_user, AppState};

pub const MAX_PEOPLE: i64 = 8;
/// A sealed body: 4,000 characters of text from the app, JSON-escaped, encrypted and base64'd, fits.
pub const MAX_MESSAGE_CHARS: usize = 40_000;
pub const MAX_TITLE_CHARS: usize = 100;
pub const MAX_CREW_NAME_CHARS: usize = 60;
pub const MAX_CLIENT_ID_CHARS: usize = 100;
/// Messages one person may post in one room per minute (their crew's replies included).
pub const MAX_POSTS_PER_MINUTE: i64 = 30;
pub const MAX_OPEN_INVITES: i64 = 20;
/// The stream sends a comment this often so proxies keep it open...
pub const STREAM_HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(25);
/// ...and ends after this long; the app reconnects with the last id it got.
pub const STREAM_LIFETIME: std::time::Duration = std::time::Duration::from_secs(5 * 60);
pub const MAX_ROOMS_CREATED: i64 = 50;
pub const INVITE_DAYS: i64 = 7;
const PAGE: i64 = 200;

pub async fn ensure_tables(db: &PgPool) -> Result<(), sqlx::Error> {
    for sql in [
        r#"CREATE TABLE IF NOT EXISTS chat_rooms (
            id UUID PRIMARY KEY,
            title TEXT NOT NULL,
            owner_id TEXT NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )"#,
        r#"CREATE TABLE IF NOT EXISTS chat_room_members (
            room_id UUID NOT NULL REFERENCES chat_rooms(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            joined_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
            PRIMARY KEY (room_id, user_id)
        )"#,
        "CREATE INDEX IF NOT EXISTS idx_chat_room_members_user ON chat_room_members(user_id)",
        r#"CREATE TABLE IF NOT EXISTS chat_room_invites (
            code TEXT PRIMARY KEY,
            room_id UUID NOT NULL REFERENCES chat_rooms(id) ON DELETE CASCADE,
            created_by TEXT NOT NULL,
            expires_at TIMESTAMPTZ NOT NULL,
            revoked_at TIMESTAMPTZ,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )"#,
        "CREATE INDEX IF NOT EXISTS idx_chat_room_invites_room ON chat_room_invites(room_id)",
        r#"CREATE TABLE IF NOT EXISTS chat_room_messages (
            id BIGSERIAL PRIMARY KEY,
            room_id UUID NOT NULL REFERENCES chat_rooms(id) ON DELETE CASCADE,
            author_id TEXT NOT NULL,
            crew_name TEXT,
            client_id TEXT NOT NULL,
            body TEXT NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            UNIQUE (room_id, author_id, client_id)
        )"#,
        "CREATE INDEX IF NOT EXISTS idx_chat_room_messages_room ON chat_room_messages(room_id, id)",
    ] {
        sqlx::query(sql).execute(db).await?;
    }
    Ok(())
}

// ── Errors ────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
pub enum RoomError {
    /// Not a member, or no such room: the same answer for both.
    NotFound,
    Invalid(&'static str),
    InviteDead,
    RoomFull,
    TooFast,
    TooMany(&'static str),
    NotAllowed,
    Db,
}

impl From<sqlx::Error> for RoomError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("rooms db error: {e}");
        RoomError::Db
    }
}

impl IntoResponse for RoomError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            RoomError::NotFound => (StatusCode::NOT_FOUND, "room_not_found"),
            RoomError::Invalid(why) => (StatusCode::BAD_REQUEST, why),
            RoomError::InviteDead => (StatusCode::GONE, "invite_expired"),
            RoomError::RoomFull => (StatusCode::CONFLICT, "room_full"),
            RoomError::TooFast => (StatusCode::TOO_MANY_REQUESTS, "too_many_messages"),
            RoomError::TooMany(why) => (StatusCode::CONFLICT, why),
            RoomError::NotAllowed => (StatusCode::FORBIDDEN, "not_allowed"),
            RoomError::Db => (StatusCode::INTERNAL_SERVER_ERROR, "server_error"),
        };
        (status, Json(json!({ "error": code }))).into_response()
    }
}

// ── Checks (pure, unit tested) ────────────────────────────────────────────

pub fn clean_title(title: Option<&str>) -> Result<String, RoomError> {
    let t = title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or("Group chat");
    if t.chars().count() > MAX_TITLE_CHARS {
        return Err(RoomError::Invalid("title_too_long"));
    }
    Ok(t.to_string())
}

pub fn check_message(body: &str, client_id: &str, crew_name: Option<&str>) -> Result<(), RoomError> {
    if body.trim().is_empty() {
        return Err(RoomError::Invalid("empty_message"));
    }
    if body.chars().count() > MAX_MESSAGE_CHARS {
        return Err(RoomError::Invalid("message_too_long"));
    }
    if client_id.is_empty() || client_id.chars().count() > MAX_CLIENT_ID_CHARS {
        return Err(RoomError::Invalid("bad_client_id"));
    }
    if let Some(name) = crew_name {
        if name.trim().is_empty() || name.chars().count() > MAX_CREW_NAME_CHARS {
            return Err(RoomError::Invalid("bad_crew_name"));
        }
    }
    Ok(())
}

pub fn invite_usable(expires_at: DateTime<Utc>, revoked_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    revoked_at.is_none() && expires_at > now
}

/// The code from a pasted invite: a bare code or a link ending in it.
pub fn invite_code(pasted: &str) -> &str {
    let s = pasted.trim();
    let s = s.split(['?', '#']).next().unwrap_or(s).trim_end_matches('/');
    s.rsplit('/').next().unwrap_or(s)
}

fn new_invite_code() -> String {
    // Two v4 UUIDs: 244 random bits.
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

// ── Data ──────────────────────────────────────────────────────────────────

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Member {
    pub user_id: String,
    pub name: String,
    pub is_owner: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct Room {
    pub id: Uuid,
    pub title: String,
    pub owner_id: String,
    pub members: Vec<Member>,
    pub last_message_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Message {
    pub id: i64,
    pub author_id: String,
    pub author_name: String,
    pub crew_name: Option<String>,
    pub client_id: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize, Debug)]
pub struct Invite {
    pub code: String,
    pub expires_at: DateTime<Utc>,
}

async fn is_member(db: &PgPool, room: Uuid, user: &str) -> Result<bool, RoomError> {
    Ok(sqlx::query("SELECT 1 FROM chat_room_members WHERE room_id = $1 AND user_id = $2")
        .bind(room)
        .bind(user)
        .fetch_optional(db)
        .await?
        .is_some())
}

async fn require_member(db: &PgPool, room: Uuid, user: &str) -> Result<(), RoomError> {
    if is_member(db, room, user).await? { Ok(()) } else { Err(RoomError::NotFound) }
}

// ── Operations (take a user id that the handler already checked) ───────────

pub async fn create_room(db: &PgPool, user: &str, title: Option<&str>) -> Result<Room, RoomError> {
    let title = clean_title(title)?;
    let mut tx = db.begin().await?;
    // One create at a time per person, so the cap holds.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('chat_rooms:' || $1))").bind(user).execute(&mut *tx).await?;
    let made: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_rooms WHERE owner_id = $1")
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
    if made >= MAX_ROOMS_CREATED {
        return Err(RoomError::TooMany("too_many_rooms"));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO chat_rooms (id, title, owner_id) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&title)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO chat_room_members (room_id, user_id) VALUES ($1, $2)")
        .bind(id)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    get_room(db, id, user).await
}

pub async fn get_room(db: &PgPool, room: Uuid, user: &str) -> Result<Room, RoomError> {
    require_member(db, room, user).await?;
    let row = sqlx::query(
        "SELECT title, owner_id, COALESCE((SELECT MAX(id) FROM chat_room_messages WHERE room_id = $1), 0) AS last
         FROM chat_rooms WHERE id = $1",
    )
    .bind(room)
    .fetch_optional(db)
    .await?
    .ok_or(RoomError::NotFound)?;
    let owner_id: String = row.get("owner_id");
    let members = sqlx::query(
        "SELECT m.user_id, COALESCE(u.name, '') AS name FROM chat_room_members m
         LEFT JOIN app_users u ON u.user_id = m.user_id
         WHERE m.room_id = $1 ORDER BY m.joined_at, m.user_id",
    )
    .bind(room)
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| {
        let user_id: String = r.get("user_id");
        Member { is_owner: user_id == owner_id, name: r.get("name"), user_id }
    })
    .collect();
    Ok(Room { id: room, title: row.get("title"), owner_id, members, last_message_id: row.get("last") })
}

pub async fn list_rooms(db: &PgPool, user: &str) -> Result<Vec<Room>, RoomError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT room_id FROM chat_room_members WHERE user_id = $1 ORDER BY joined_at DESC",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    let mut rooms = Vec::with_capacity(ids.len());
    for id in ids {
        // shortcut: one query per room; a person is in a handful. Batch if lists grow.
        rooms.push(get_room(db, id, user).await?);
    }
    Ok(rooms)
}

pub async fn create_invite(db: &PgPool, room: Uuid, user: &str) -> Result<Invite, RoomError> {
    require_member(db, room, user).await?;
    let open: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM chat_room_invites WHERE room_id = $1 AND revoked_at IS NULL AND expires_at > NOW()",
    )
    .bind(room)
    .fetch_one(db)
    .await?;
    if open >= MAX_OPEN_INVITES {
        return Err(RoomError::TooMany("too_many_invites"));
    }
    let invite = Invite { code: new_invite_code(), expires_at: Utc::now() + Duration::days(INVITE_DAYS) };
    sqlx::query("INSERT INTO chat_room_invites (code, room_id, created_by, expires_at) VALUES ($1, $2, $3, $4)")
        .bind(&invite.code)
        .bind(room)
        .bind(user)
        .bind(invite.expires_at)
        .execute(db)
        .await?;
    Ok(invite)
}

/// The link's maker or the room's owner can turn a link off.
pub async fn revoke_invite(db: &PgPool, room: Uuid, code: &str, user: &str) -> Result<(), RoomError> {
    require_member(db, room, user).await?;
    let done = sqlx::query(
        "UPDATE chat_room_invites i SET revoked_at = NOW() FROM chat_rooms r
         WHERE i.code = $1 AND i.room_id = $2 AND r.id = i.room_id AND (i.created_by = $3 OR r.owner_id = $3)",
    )
    .bind(code)
    .bind(room)
    .bind(user)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 { Err(RoomError::NotAllowed) } else { Ok(()) }
}

pub async fn join(db: &PgPool, pasted: &str, user: &str) -> Result<Room, RoomError> {
    let code = invite_code(pasted);
    let mut tx = db.begin().await?;
    let row = sqlx::query("SELECT room_id, expires_at, revoked_at FROM chat_room_invites WHERE code = $1")
        .bind(code)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(RoomError::InviteDead)?;
    let room: Uuid = row.get("room_id");
    if !invite_usable(row.get("expires_at"), row.get("revoked_at"), Utc::now()) {
        return Err(RoomError::InviteDead);
    }
    // Lock the room so two joins can't both take the last seat.
    sqlx::query("SELECT id FROM chat_rooms WHERE id = $1 FOR UPDATE")
        .bind(room)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(RoomError::InviteDead)?;
    let already = sqlx::query("SELECT 1 FROM chat_room_members WHERE room_id = $1 AND user_id = $2")
        .bind(room)
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
    if !already {
        let people: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_room_members WHERE room_id = $1")
            .bind(room)
            .fetch_one(&mut *tx)
            .await?;
        if people >= MAX_PEOPLE {
            return Err(RoomError::RoomFull);
        }
        sqlx::query("INSERT INTO chat_room_members (room_id, user_id) VALUES ($1, $2)")
            .bind(room)
            .bind(user)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    get_room(db, room, user).await
}

/// Leave (target == actor) or, for the owner, remove someone. The owner leaving
/// hands the room to the longest-standing member; the last one out deletes it.
pub async fn remove_member(db: &PgPool, room: Uuid, target: &str, actor: &str) -> Result<(), RoomError> {
    let mut tx = db.begin().await?;
    let owner: String = sqlx::query_scalar("SELECT owner_id FROM chat_rooms WHERE id = $1 FOR UPDATE")
        .bind(room)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(RoomError::NotFound)?;
    let actor_in = sqlx::query("SELECT 1 FROM chat_room_members WHERE room_id = $1 AND user_id = $2")
        .bind(room)
        .bind(actor)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
    if !actor_in {
        return Err(RoomError::NotFound);
    }
    if target != actor && owner != actor {
        return Err(RoomError::NotAllowed);
    }
    let gone = sqlx::query("DELETE FROM chat_room_members WHERE room_id = $1 AND user_id = $2")
        .bind(room)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(RoomError::NotFound);
    }
    let next: Option<String> = sqlx::query_scalar(
        "SELECT user_id FROM chat_room_members WHERE room_id = $1 ORDER BY joined_at, user_id LIMIT 1",
    )
    .bind(room)
    .fetch_optional(&mut *tx)
    .await?;
    match next {
        None => {
            sqlx::query("DELETE FROM chat_rooms WHERE id = $1").bind(room).execute(&mut *tx).await?;
        }
        Some(next) if target == owner => {
            sqlx::query("UPDATE chat_rooms SET owner_id = $2 WHERE id = $1").bind(room).bind(next).execute(&mut *tx).await?;
        }
        Some(_) => {}
    }
    tx.commit().await?;
    Ok(())
}

const MESSAGE_COLUMNS: &str = "m.id, m.author_id, COALESCE(u.name, '') AS author_name, m.crew_name, m.client_id, m.body, m.created_at";

fn message_from(r: &sqlx::postgres::PgRow) -> Message {
    Message {
        id: r.get("id"),
        author_id: r.get("author_id"),
        author_name: r.get("author_name"),
        crew_name: r.get("crew_name"),
        client_id: r.get("client_id"),
        body: r.get("body"),
        created_at: r.get("created_at"),
    }
}

pub async fn messages_after(db: &PgPool, room: Uuid, user: &str, after: i64, limit: i64) -> Result<Vec<Message>, RoomError> {
    require_member(db, room, user).await?;
    let rows = sqlx::query(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM chat_room_messages m LEFT JOIN app_users u ON u.user_id = m.author_id
         WHERE m.room_id = $1 AND m.id > $2 ORDER BY m.id LIMIT $3"
    ))
    .bind(room)
    .bind(after)
    .bind(limit.clamp(1, PAGE))
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(message_from).collect())
}

async fn find_message(db: &PgPool, room: Uuid, user: &str, client_id: &str) -> Result<Option<Message>, RoomError> {
    let row = sqlx::query(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM chat_room_messages m LEFT JOIN app_users u ON u.user_id = m.author_id
         WHERE m.room_id = $1 AND m.author_id = $2 AND m.client_id = $3"
    ))
    .bind(room)
    .bind(user)
    .bind(client_id)
    .fetch_optional(db)
    .await?;
    Ok(row.as_ref().map(message_from))
}

/// The advisory lock key that orders posts ("zwrm").
const POST_LOCK: i64 = 0x7a77_726d;

/// Post a message. Sending the same `client_id` again returns the first copy.
pub async fn post_message(
    db: &PgPool,
    room: Uuid,
    user: &str,
    client_id: &str,
    body: &str,
    crew_name: Option<&str>,
) -> Result<Message, RoomError> {
    check_message(body, client_id, crew_name)?;
    require_member(db, room, user).await?;
    if let Some(m) = find_message(db, room, user, client_id).await? {
        return Ok(m);
    }
    let recent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM chat_room_messages WHERE room_id = $1 AND author_id = $2 AND created_at > NOW() - INTERVAL '1 minute'",
    )
    .bind(room)
    .bind(user)
    .fetch_one(db)
    .await?;
    if recent >= MAX_POSTS_PER_MINUTE {
        return Err(RoomError::TooFast);
    }
    // One post at a time, so ids commit in order: a stream that sent id 11 can never
    // later miss an id 10 that was still being written. Posts are a few a minute.
    let mut tx = db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(POST_LOCK).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO chat_room_messages (room_id, author_id, crew_name, client_id, body) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (room_id, author_id, client_id) DO NOTHING",
    )
    .bind(room)
    .bind(user)
    .bind(crew_name.map(str::trim))
    .bind(client_id)
    .bind(body)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let _ = posted().send(room);
    find_message(db, room, user, client_id).await?.ok_or(RoomError::Db)
}

// ── Push: one stream per signed-in app, for all its rooms ─────────────────

/// Wakes open streams when a room gets a message.
// shortcut: in-process, as there is one API container; with more, wake through Postgres LISTEN/NOTIFY.
fn posted() -> &'static broadcast::Sender<Uuid> {
    static TX: OnceLock<broadcast::Sender<Uuid>> = OnceLock::new();
    TX.get_or_init(|| broadcast::channel(256).0)
}

/// Messages newer than `since` in every room this person is in, oldest first.
/// Message ids are global, so one number covers all rooms.
pub async fn messages_since(db: &PgPool, user: &str, since: i64, limit: i64) -> Result<Vec<(Uuid, Message)>, RoomError> {
    let rows = sqlx::query(&format!(
        "SELECT m.room_id, {MESSAGE_COLUMNS} FROM chat_room_messages m
         JOIN chat_room_members r ON r.room_id = m.room_id AND r.user_id = $1
         LEFT JOIN app_users u ON u.user_id = m.author_id
         WHERE m.id > $2 ORDER BY m.id LIMIT $3"
    ))
    .bind(user)
    .bind(since)
    .bind(limit.clamp(1, PAGE))
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(|r| (r.get("room_id"), message_from(r))).collect())
}

/// Everything newer than `since` first, then each new message as it's posted,
/// until `STREAM_LIFETIME` is up or the reader goes away.
pub fn message_stream(db: PgPool, user: String, mut since: i64) -> ReceiverStream<(Uuid, Message)> {
    // Subscribe before the first read, so nothing posted in between is missed.
    let mut woken = posted().subscribe();
    let (tx, rx) = mpsc::channel(PAGE as usize);
    tokio::spawn(async move {
        let end = tokio::time::sleep(STREAM_LIFETIME);
        tokio::pin!(end);
        loop {
            loop {
                let Ok(page) = messages_since(&db, &user, since, PAGE).await else { return };
                let full = page.len() == PAGE as usize;
                for item in page {
                    since = item.1.id;
                    if tx.send(item).await.is_err() {
                        return;
                    }
                }
                if !full {
                    break;
                }
            }
            // shortcut: every post wakes every stream for one indexed query; fine for now, filter by member if streams pile up.
            tokio::select! {
                _ = &mut end => return,
                _ = tx.closed() => return,
                r = woken.recv() => if let Err(broadcast::error::RecvError::Closed) = r { return },
            }
        }
    });
    ReceiverStream::new(rx)
}

// ── HTTP ──────────────────────────────────────────────────────────────────

async fn user_id(state: &AppState, headers: &HeaderMap) -> Result<String, Response> {
    let access = ensure_gateway_access(state, headers).await.map_err(IntoResponse::into_response)?;
    match resolve_app_user(state, access).await {
        Ok(Some(user)) => Ok(user.user_id),
        // The service token is not a person and can't be in a room.
        Ok(None) => Err(StatusCode::UNAUTHORIZED.into_response()),
        Err(status) => Err(status.into_response()),
    }
}

fn reply<T: Serialize>(me: &str, r: Result<T, RoomError>, key: &str) -> Response {
    match r {
        Ok(v) => Json(json!({ "me": me, key: v })).into_response(),
        Err(e) => e.into_response(),
    }
}

macro_rules! me {
    ($state:expr, $headers:expr) => {
        match user_id(&$state, &$headers).await {
            Ok(id) => id,
            Err(resp) => return resp,
        }
    };
}

#[derive(Deserialize)]
pub struct CreateBody {
    title: Option<String>,
}

pub async fn http_create(State(state): State<AppState>, headers: HeaderMap, Json(b): Json<CreateBody>) -> Response {
    let me = me!(state, headers);
    reply(&me, create_room(&state.db, &me, b.title.as_deref()).await, "room")
}

pub async fn http_list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let me = me!(state, headers);
    reply(&me, list_rooms(&state.db, &me).await, "rooms")
}

pub async fn http_get(State(state): State<AppState>, headers: HeaderMap, Path(room): Path<Uuid>) -> Response {
    let me = me!(state, headers);
    reply(&me, get_room(&state.db, room, &me).await, "room")
}

pub async fn http_invite(State(state): State<AppState>, headers: HeaderMap, Path(room): Path<Uuid>) -> Response {
    let me = me!(state, headers);
    reply(&me, create_invite(&state.db, room, &me).await, "invite")
}

pub async fn http_revoke_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((room, code)): Path<(Uuid, String)>,
) -> Response {
    let me = me!(state, headers);
    reply(&me, revoke_invite(&state.db, room, &code, &me).await, "ok")
}

#[derive(Deserialize)]
pub struct JoinBody {
    code: String,
}

pub async fn http_join(State(state): State<AppState>, headers: HeaderMap, Json(b): Json<JoinBody>) -> Response {
    let me = me!(state, headers);
    reply(&me, join(&state.db, &b.code, &me).await, "room")
}

/// `DELETE /api/rooms/:id/members/:user_id`; `me` leaves.
pub async fn http_remove_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((room, target)): Path<(Uuid, String)>,
) -> Response {
    let me = me!(state, headers);
    let target = if target == "me" { me.clone() } else { target };
    reply(&me, remove_member(&state.db, room, &target, &me).await, "ok")
}

#[derive(Deserialize)]
pub struct AfterQuery {
    #[serde(default)]
    after: i64,
    limit: Option<i64>,
}

pub async fn http_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(room): Path<Uuid>,
    Query(q): Query<AfterQuery>,
) -> Response {
    let me = me!(state, headers);
    reply(&me, messages_after(&state.db, room, &me, q.after, q.limit.unwrap_or(PAGE)).await, "messages")
}

#[derive(Deserialize)]
pub struct PostBody {
    client_id: String,
    body: String,
    crew_name: Option<String>,
}

pub async fn http_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(room): Path<Uuid>,
    Json(b): Json<PostBody>,
) -> Response {
    let me = me!(state, headers);
    reply(&me, post_message(&state.db, room, &me, &b.client_id, &b.body, b.crew_name.as_deref()).await, "message")
}

#[derive(Deserialize)]
pub struct StreamQuery {
    since: Option<i64>,
}

/// `GET /api/rooms/stream?since=<id>` (or `Last-Event-ID`): Server-Sent Events,
/// one `message` event per message in any of your rooms, `{ room_id, message }`.
pub async fn http_stream(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<StreamQuery>) -> Response {
    let me = me!(state, headers);
    let last_id = headers.get("last-event-id").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
    let events = message_stream(state.db.clone(), me, last_id.or(q.since).unwrap_or(0)).map(|(room_id, message)| {
        Event::default().id(message.id.to_string()).event("message").json_data(json!({ "room_id": room_id, "message": message }))
    });
    Sse::new(events).keep_alive(KeepAlive::new().interval(STREAM_HEARTBEAT).text("ping")).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_default_and_cap() {
        assert_eq!(clean_title(None).unwrap(), "Group chat");
        assert_eq!(clean_title(Some("  ")).unwrap(), "Group chat");
        assert_eq!(clean_title(Some(" Trip ")).unwrap(), "Trip");
        assert_eq!(clean_title(Some(&"é".repeat(100))).unwrap().chars().count(), 100);
        assert_eq!(clean_title(Some(&"a".repeat(101))), Err(RoomError::Invalid("title_too_long")));
    }

    #[test]
    fn messages_are_checked() {
        assert!(check_message("hi", "m1", None).is_ok());
        assert!(check_message("hi", "m1", Some("Ada")).is_ok());
        assert_eq!(check_message(" \n", "m1", None), Err(RoomError::Invalid("empty_message")));
        // Counted in characters, not bytes.
        assert!(check_message(&"字".repeat(MAX_MESSAGE_CHARS), "m1", None).is_ok());
        assert_eq!(check_message(&"a".repeat(MAX_MESSAGE_CHARS + 1), "m1", None), Err(RoomError::Invalid("message_too_long")));
        assert_eq!(check_message("hi", "", None), Err(RoomError::Invalid("bad_client_id")));
        assert_eq!(check_message("hi", &"x".repeat(101), None), Err(RoomError::Invalid("bad_client_id")));
        assert_eq!(check_message("hi", "m1", Some(" ")), Err(RoomError::Invalid("bad_crew_name")));
    }

    #[test]
    fn invites_expire_and_revoke() {
        let now = Utc::now();
        assert!(invite_usable(now + Duration::hours(1), None, now));
        assert!(!invite_usable(now, None, now));
        assert!(!invite_usable(now + Duration::hours(1), Some(now), now));
    }

    #[test]
    fn pasted_links_give_the_code() {
        assert_eq!(invite_code("abc123"), "abc123");
        assert_eq!(invite_code(" https://tryzwork.app/join/abc123 "), "abc123");
        assert_eq!(invite_code("https://tryzwork.app/join/abc123/?ref=x"), "abc123");
        assert_eq!(invite_code("zwork://join/abc123#x"), "abc123");
        let c = new_invite_code();
        assert_eq!(c.len(), 64);
        assert_ne!(c, new_invite_code());
    }

    #[test]
    fn errors_map_to_statuses() {
        assert_eq!(RoomError::NotFound.into_response().status(), StatusCode::NOT_FOUND);
        assert_eq!(RoomError::RoomFull.into_response().status(), StatusCode::CONFLICT);
        assert_eq!(RoomError::TooFast.into_response().status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(RoomError::InviteDead.into_response().status(), StatusCode::GONE);
    }

    /// Runs against a real Postgres when `ZWORK_TEST_DATABASE_URL` is set
    /// (a throwaway database: it creates tables). Skipped otherwise.
    async fn test_db() -> Option<PgPool> {
        let url = std::env::var("ZWORK_TEST_DATABASE_URL").ok()?;
        let db = sqlx::postgres::PgPoolOptions::new().max_connections(5).connect(&url).await.expect("test db");
        // Tests run in parallel; two CREATE TABLE IF NOT EXISTS at once can clash on a fresh database.
        static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _setup = SETUP.lock().await;
        sqlx::query("CREATE TABLE IF NOT EXISTS app_users (user_id TEXT PRIMARY KEY, email TEXT NOT NULL, name TEXT NOT NULL)")
            .execute(&db)
            .await
            .unwrap();
        ensure_tables(&db).await.unwrap();
        Some(db)
    }

    async fn person(db: &PgPool, name: &str) -> String {
        let id = format!("u_{}", Uuid::new_v4().simple());
        sqlx::query("INSERT INTO app_users (user_id, email, name) VALUES ($1, $2, $3)")
            .bind(&id)
            .bind(format!("{id}@test.invalid"))
            .bind(name)
            .execute(db)
            .await
            .unwrap();
        id
    }

    #[tokio::test]
    async fn two_people_and_crew_chat_in_a_room() {
        let Some(db) = test_db().await else { return eprintln!("skipped: ZWORK_TEST_DATABASE_URL not set") };
        let (sam, kim, eve) = (person(&db, "Sam").await, person(&db, "Kim").await, person(&db, "Eve").await);

        let room = create_room(&db, &sam, Some("Trip")).await.unwrap();
        assert_eq!(room.members, vec![Member { user_id: sam.clone(), name: "Sam".into(), is_owner: true }]);

        // A stranger sees nothing and can't post, invite or leave: 404, same as no room.
        assert_eq!(get_room(&db, room.id, &eve).await.unwrap_err(), RoomError::NotFound);
        assert_eq!(messages_after(&db, room.id, &eve, 0, 50).await.unwrap_err(), RoomError::NotFound);
        assert_eq!(post_message(&db, room.id, &eve, "x", "hi", None).await.unwrap_err(), RoomError::NotFound);
        assert_eq!(create_invite(&db, room.id, &eve).await.unwrap_err(), RoomError::NotFound);
        assert_eq!(remove_member(&db, room.id, &sam, &eve).await.unwrap_err(), RoomError::NotFound);
        assert_eq!(get_room(&db, Uuid::new_v4(), &sam).await.unwrap_err(), RoomError::NotFound);

        // Kim joins by the pasted link; joining twice is fine.
        let invite = create_invite(&db, room.id, &sam).await.unwrap();
        let link = format!("https://tryzwork.app/join/{}", invite.code);
        assert_eq!(join(&db, &link, &kim).await.unwrap().members.len(), 2);
        assert_eq!(join(&db, &invite.code, &kim).await.unwrap().members.len(), 2);
        assert_eq!(join(&db, "nope", &eve).await.unwrap_err(), RoomError::InviteDead);

        // Messages in order; a retry with the same client id posts nothing new.
        let a = post_message(&db, room.id, &sam, "local-1", "where to?", None).await.unwrap();
        let again = post_message(&db, room.id, &sam, "local-1", "where to?", None).await.unwrap();
        assert_eq!(a.id, again.id);
        let b = post_message(&db, room.id, &kim, "local-1", "@Ada find flights", None).await.unwrap();
        let c = post_message(&db, room.id, &sam, "local-2", "found three", Some("Ada")).await.unwrap();
        let all = messages_after(&db, room.id, &kim, 0, 50).await.unwrap();
        assert_eq!(all.iter().map(|m| m.id).collect::<Vec<_>>(), vec![a.id, b.id, c.id]);
        assert_eq!((all[1].author_name.as_str(), all[2].crew_name.as_deref()), ("Kim", Some("Ada")));
        assert_eq!(messages_after(&db, room.id, &kim, b.id, 50).await.unwrap(), vec![c.clone()]);
        assert_eq!(get_room(&db, room.id, &kim).await.unwrap().last_message_id, c.id);
        assert_eq!(list_rooms(&db, &kim).await.unwrap().len(), 1);

        // Only the owner removes others; Kim can't remove Sam.
        assert_eq!(remove_member(&db, room.id, &sam, &kim).await.unwrap_err(), RoomError::NotAllowed);

        // A revoked link stops working; only its maker or the owner can revoke.
        let link2 = create_invite(&db, room.id, &kim).await.unwrap();
        let link3 = create_invite(&db, room.id, &sam).await.unwrap();
        assert_eq!(revoke_invite(&db, room.id, &link3.code, &kim).await.unwrap_err(), RoomError::NotAllowed);
        revoke_invite(&db, room.id, &link2.code, &sam).await.unwrap();
        assert_eq!(join(&db, &link2.code, &eve).await.unwrap_err(), RoomError::InviteDead);

        // Owner leaves: Kim takes over and loses nothing; Sam loses access at once.
        remove_member(&db, room.id, &sam, &sam).await.unwrap();
        assert_eq!(messages_after(&db, room.id, &sam, 0, 50).await.unwrap_err(), RoomError::NotFound);
        let after = get_room(&db, room.id, &kim).await.unwrap();
        assert_eq!((after.owner_id.as_str(), after.members.len()), (kim.as_str(), 1));

        // Last one out deletes the room and its messages.
        remove_member(&db, room.id, &kim, &kim).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_room_messages WHERE room_id = $1")
            .bind(room.id)
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn limits_hold() {
        let Some(db) = test_db().await else { return eprintln!("skipped: ZWORK_TEST_DATABASE_URL not set") };
        let owner = person(&db, "Owner").await;
        let room = create_room(&db, &owner, None).await.unwrap();
        let invite = create_invite(&db, room.id, &owner).await.unwrap();

        // Eight people fill it, even when they all join at once.
        let mut people = Vec::new();
        for i in 0..10 {
            people.push(person(&db, &format!("P{i}")).await);
        }
        let joins = futures::future::join_all(people.iter().map(|p| join(&db, &invite.code, p))).await;
        assert_eq!(joins.iter().filter(|r| r.is_ok()).count(), (MAX_PEOPLE - 1) as usize);
        assert!(joins.iter().filter(|r| r.is_err()).all(|r| matches!(r, Err(RoomError::RoomFull))));
        assert_eq!(get_room(&db, room.id, &owner).await.unwrap().members.len(), MAX_PEOPLE as usize);

        // Thirty messages a minute, then wait.
        for i in 0..MAX_POSTS_PER_MINUTE {
            post_message(&db, room.id, &owner, &format!("c{i}"), "hi", None).await.unwrap();
        }
        assert_eq!(post_message(&db, room.id, &owner, "over", "hi", None).await.unwrap_err(), RoomError::TooFast);
        // A retry of one already sent still answers.
        assert!(post_message(&db, room.id, &owner, "c0", "hi", None).await.is_ok());

        // Open links are capped.
        for _ in 1..MAX_OPEN_INVITES {
            create_invite(&db, room.id, &owner).await.unwrap();
        }
        assert_eq!(create_invite(&db, room.id, &owner).await.unwrap_err(), RoomError::TooMany("too_many_invites"));

        // Expired links don't join.
        let old = create_invite_at(&db, room.id, &owner, Utc::now() - Duration::minutes(1)).await;
        let late = person(&db, "Late").await;
        assert_eq!(join(&db, &old, &late).await.unwrap_err(), RoomError::InviteDead);
    }

    #[tokio::test]
    async fn the_stream_replays_then_pushes_only_your_rooms() {
        let Some(db) = test_db().await else { return eprintln!("skipped: ZWORK_TEST_DATABASE_URL not set") };
        let (sam, kim) = (person(&db, "Sam").await, person(&db, "Kim").await);
        let ours = create_room(&db, &sam, None).await.unwrap();
        join(&db, &create_invite(&db, ours.id, &sam).await.unwrap().code, &kim).await.unwrap();
        let theirs = create_room(&db, &sam, None).await.unwrap();
        let seen = post_message(&db, ours.id, &sam, "a", "seen already", None).await.unwrap();
        let missed = post_message(&db, ours.id, &sam, "b", "sent while Kim was away", None).await.unwrap();
        post_message(&db, theirs.id, &sam, "c", "not Kim's room", None).await.unwrap();

        // Reconnecting with the last id seen replays only what came after, in Kim's rooms.
        let mut stream = message_stream(db.clone(), kim.clone(), seen.id);
        assert_eq!(next_event(&mut stream).await, (ours.id, missed.clone()));

        // A new post arrives on the open stream; nobody asks for it.
        post_message(&db, theirs.id, &sam, "d", "still not Kim's", None).await.unwrap();
        let live = post_message(&db, ours.id, &sam, "e", "live", None).await.unwrap();
        assert_eq!(next_event(&mut stream).await, (ours.id, live));
    }

    #[tokio::test]
    async fn a_slow_post_never_lets_a_later_id_overtake_it() {
        let Some(db) = test_db().await else { return eprintln!("skipped: ZWORK_TEST_DATABASE_URL not set") };
        let sam = person(&db, "Sam").await;
        let room = create_room(&db, &sam, None).await.unwrap();
        let first = post_message(&db, room.id, &sam, "a", "first", None).await.unwrap();
        let mut stream = message_stream(db.clone(), sam.clone(), first.id);

        // A post that has its id but hasn't committed yet...
        let mut slow = db.begin().await.unwrap();
        sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(POST_LOCK).execute(&mut *slow).await.unwrap();
        let slow_id: i64 = sqlx::query_scalar("INSERT INTO chat_room_messages (room_id, author_id, client_id, body) VALUES ($1, $2, 'b', 'slow') RETURNING id")
            .bind(room.id)
            .bind(&sam)
            .fetch_one(&mut *slow)
            .await
            .unwrap();
        // ...holds back the next one, so it can't be sent first.
        let next = tokio::spawn({
            let (db, sam) = (db.clone(), sam.clone());
            async move { post_message(&db, room.id, &sam, "c", "fast", None).await.unwrap() }
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!next.is_finished());
        slow.commit().await.unwrap();
        let _ = posted().send(room.id);
        let next = next.await.unwrap();
        assert!(next.id > slow_id);
        assert_eq!(next_event(&mut stream).await.1.id, slow_id);
        assert_eq!(next_event(&mut stream).await.1.id, next.id);
    }

    async fn next_event(s: &mut ReceiverStream<(Uuid, Message)>) -> (Uuid, Message) {
        tokio::time::timeout(std::time::Duration::from_secs(5), s.next()).await.expect("an event in time").expect("stream open")
    }

    async fn create_invite_at(db: &PgPool, room: Uuid, by: &str, expires_at: DateTime<Utc>) -> String {
        let code = new_invite_code();
        sqlx::query("INSERT INTO chat_room_invites (code, room_id, created_by, expires_at) VALUES ($1, $2, $3, $4)")
            .bind(&code)
            .bind(room)
            .bind(by)
            .bind(expires_at)
            .execute(db)
            .await
            .unwrap();
        code
    }
}
