//! Shared group chats: a local group chat linked to a room in the zWork cloud, so
//! other zWork users can be in it too. Plan: docs/plans/group-chat-with-people.md.
//!
//! Messages are end-to-end encrypted: each room has a random key, made here by
//! whoever shared it and passed on in the invite link's `#k=` part, which never
//! reaches the server. The cloud relays and stores only sealed text. When someone
//! leaves or is removed, the group's owner makes a new key and passes it to each
//! person still in the group, sealed to that person's own key (X25519, made here per
//! group; the public half rides inside every sealed message). New messages use the new
//! key; earlier keys are kept, so earlier messages still open for those who had them.
//! This module keeps each linked chat in step with
//! its room. Up: every few seconds it checks, locally, for messages the room
//! hasn't got (yours, and your crew's finished replies) and posts them. Down: one
//! open stream from the cloud, for all your rooms, brings everyone else's messages
//! as they're sent; none is open while you have no shared rooms. Your crew still
//! runs here, on your allowance; another person's message wakes it only when it
//! @mentions one of your crew.
//!
//! Rows from the room carry `speaker = "room:<label>"` ("room:Kim", or
//! "room:Ada (Kim's crew)" for someone else's crew), so the app can show who
//! wrote them.

use crate::chatstore::{self, ChatMessage};
use crate::http_body::{self, CappedBody};
use axum::{
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

/// How often to look for local messages to post. Local only: the network is used when there's something to send.
const PUSH_EVERY: Duration = Duration::from_secs(3);
/// Waits between stream reconnects, in seconds, after 0, 1, 2... failures in a row.
const BACKOFF: [u64; 6] = [1, 2, 5, 10, 20, 30];
/// While the stream can't connect, fetch what's new the old way at most this often.
const CATCH_UP_EVERY: Duration = Duration::from_secs(60);
/// The cloud sends a heartbeat every 25 s; this long without one means the connection is dead.
const STREAM_SILENCE: Duration = Duration::from_secs(60);
const PAGE: usize = 200;
/// How long to hold back messages whose key hasn't come before showing them as unopenable.
const WAIT_FOR_KEY: Duration = Duration::from_secs(120);
pub const MAX_CHARS: usize = 4_000;
pub const SPEAKER_PREFIX: &str = "room:";

// ── Links: which local chat is which room ─────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub chat_id: String,
    pub room_id: String,
    /// Our cloud user id, as the room reports it.
    #[serde(default)]
    pub me: String,
    /// The last room message id added here.
    #[serde(default)]
    pub after: i64,
    /// Local message ids the room already has (sent from here or taken from it).
    // shortcut: grows with the chat; fine for text chats of a few thousand rows. Trim to a watermark if it shows up.
    #[serde(default)]
    pub seen: HashSet<String>,
    /// The room's key (base64url, 32 bytes). Empty for a room shared before encryption.
    #[serde(default)]
    pub key: String,
    /// Which key `key` is: 0 at first, one more each time the key changes.
    #[serde(default)]
    pub epoch: u32,
    /// Earlier keys, by epoch, so earlier messages still open.
    #[serde(default)]
    pub old_keys: BTreeMap<u32, String>,
    /// Our private key for this group (X25519, base64url), made on first use. Never leaves this computer.
    #[serde(default)]
    pub secret: String,
    /// Other people's public keys, by cloud user id, as their sealed messages first gave them.
    #[serde(default)]
    pub pubs: HashMap<String, String>,
    /// People who left or were removed, with the last epoch they had: never given a newer key.
    #[serde(default)]
    pub gone: HashMap<String, u32>,
    /// Someone left or was removed and the key hasn't changed since.
    #[serde(default)]
    pub rekey: bool,
    /// People asking for the current key, with the epoch they have.
    #[serde(default)]
    pub asks: BTreeMap<String, u32>,
    /// The first room message held back because its key hasn't come yet (0: none).
    #[serde(default)]
    pub waiting: i64,
    /// The newest epoch seen in the room; above `epoch` means we need a key.
    #[serde(default)]
    pub want: u32,
    /// The epoch we last asked for, and when (unix ms).
    #[serde(default)]
    pub asked: u32,
    #[serde(default)]
    pub asked_at: u64,
    /// Epochs up to this one we stopped waiting for: their messages read "couldn't be opened".
    #[serde(default)]
    pub no_key: u32,
    /// People the group's starter removed. Back in only with a link made after that.
    #[serde(default)]
    pub removed: BTreeSet<String>,
    /// Removed people who got back in with an old link: the starter takes them out again.
    #[serde(default)]
    pub kick: BTreeSet<String>,
}

fn links_path() -> std::path::PathBuf {
    crate::paths::home_dir().join("rooms.json")
}

pub fn load_links() -> Vec<Link> {
    std::fs::read_to_string(links_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_links(links: &[Link]) {
    if let Ok(s) = serde_json::to_string_pretty(links) {
        if let Err(e) = crate::paths::replace_file(&links_path(), s.as_bytes()) {
            tracing::warn!("could not save rooms.json: {e}");
        }
    }
}

/// One sync or link change at a time: the loop and the routes all go through it.
fn gate() -> &'static tokio::sync::Mutex<()> {
    static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &GATE
}

/// Signalled when links change, so the stream opens when the first room is shared and closes after the last one goes.
fn links_changed() -> &'static tokio::sync::Notify {
    static CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();
    &CHANGED
}

fn update_link(link: &Link) {
    let mut all = load_links();
    match all.iter_mut().find(|l| l.chat_id == link.chat_id) {
        Some(l) => *l = link.clone(),
        None => all.push(link.clone()),
    }
    save_links(&all);
    links_changed().notify_one();
}

fn drop_link(chat_id: &str) {
    let mut all = load_links();
    all.retain(|l| l.chat_id != chat_id);
    save_links(&all);
    links_changed().notify_one();
}

// ── The cloud ─────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
pub enum CloudError {
    SignedOut,
    Offline,
    /// The room service isn't on this server yet (a 404 with no room error code).
    Unavailable,
    /// The room said no: status and its error code.
    Refused(u16, String),
}

#[derive(Clone)]
pub struct Cloud {
    pub base: String,
    pub token: String,
}

impl Cloud {
    pub fn from_settings() -> Result<Cloud, CloudError> {
        let settings = crate::settings::load();
        let token = settings.api_keys.get("zwork_router").map(|t| t.trim().to_string()).unwrap_or_default();
        if token.is_empty() {
            return Err(CloudError::SignedOut);
        }
        // ZWORK_ROOMS_API_BASE: a test or local relay instead of the signed-in cloud.
        let base = std::env::var("ZWORK_ROOMS_API_BASE")
            .ok()
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| crate::logs_report::cloud_base(&settings));
        let base = base.trim_end_matches('/').to_string();
        Ok(Cloud { base, token })
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, CloudError> {
        let mut req = reqwest::Client::new()
            .request(method, format!("{}/rooms{path}", self.base))
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(20));
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.map_err(|_| CloudError::Offline)?;
        let status = resp.status();
        let v: Value = resp.json_capped(http_body::API).await.unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(v);
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(CloudError::SignedOut);
        }
        let code = v.get("error").and_then(Value::as_str).unwrap_or("").to_string();
        Err(refusal(status.as_u16(), code))
    }
}

fn refusal(status: u16, code: String) -> CloudError {
    if status == 404 && code.is_empty() { CloudError::Unavailable } else { CloudError::Refused(status, code) }
}

fn plain(e: &CloudError) -> &'static str {
    match e {
        CloudError::SignedOut => "Sign in to zWork to chat with other people.",
        CloudError::Offline => "Couldn't reach zWork. Check your internet connection and try again.",
        CloudError::Unavailable => "Group chats with other people aren't switched on yet. Your crew group chats work as usual.",
        CloudError::Refused(404, _) => "That group isn't there any more, or you're no longer in it.",
        CloudError::Refused(_, c) if c == "invite_expired" => "That invite link has expired or was turned off. Ask for a new one.",
        CloudError::Refused(_, c) if c == "room_full" => "That group is full.",
        CloudError::Refused(_, c) if c == "too_many_messages" => "You're sending messages very fast. Wait a minute and try again.",
        CloudError::Refused(_, c) if c == "too_many_invites" => "This group has a lot of open invite links. Turn some off first.",
        CloudError::Refused(_, c) if c == "too_many_rooms" => "You've made a lot of shared groups. Leave one first.",
        CloudError::Refused(_, _) => "zWork couldn't do that. Try again.",
    }
}

// ── End-to-end encryption (pure, tested) ──────────────────────────────────

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chacha20poly1305::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    XChaCha20Poly1305, XNonce,
};

/// Shown in place of a message that doesn't open (wrong key, changed on the way, or not sealed).
pub const UNREADABLE: &str = "This message couldn't be opened.";

pub fn new_key() -> String {
    B64.encode(XChaCha20Poly1305::generate_key(&mut OsRng))
}

fn cipher(key: &str) -> Option<XChaCha20Poly1305> {
    XChaCha20Poly1305::new_from_slice(&B64.decode(key).ok()?).ok()
}

/// What's sealed: the text and, for a crew's reply, the crew member's name. A
/// change to the group (someone joined, a rename) also carries `event`; an app
/// from before events shows `body`, which says the same in words.
#[derive(Serialize, Deserialize, Default)]
struct Sealed {
    body: String,
    crew: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    event: Option<Event>,
    /// The sender's public key for this group, so a new key can be sealed to them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pk: Option<String>,
    /// With a `rekey` event: a new key, sealed to each person it's for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<Grant>,
}

/// A new group key `e`, sealed separately to each person (cloud user id → `nonce.ciphertext`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
struct Grant {
    e: u32,
    to: BTreeMap<String, String>,
}

/// A change to the group, shown as a line in the thread ("Kim joined").
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Event {
    /// joined, left, renamed, added, removed_crew or removed; or, never shown, `key` (asking
    /// for the current key) and `rekey` (a new key, in the sealed message's `grant`).
    pub kind: String,
    /// The new name, the crew member's name, or the removed person's name.
    #[serde(default)]
    pub value: String,
    /// For `removed`: the removed person's cloud user id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
}

impl Event {
    pub fn new(kind: &str, value: &str) -> Event {
        Event { kind: kind.into(), value: value.into(), user: String::new() }
    }
}

/// The thread line for an event: "Kim joined", "You added Researcher". `me` is our cloud id.
pub fn event_line(who: &str, ev: &Event, me: &str) -> String {
    let what = match ev.kind.as_str() {
        "joined" => "joined".to_string(),
        "left" => "left".to_string(),
        "renamed" => format!("renamed the group to \u{201c}{}\u{201d}", ev.value),
        "added" => format!("added {}", ev.value),
        "removed_crew" => format!("removed {}", ev.value),
        "removed" if !me.is_empty() && ev.user == me => "removed you".to_string(),
        "removed" => format!("removed {}", ev.value),
        _ => "changed the group".to_string(),
    };
    format!("{who} {what}").trim().to_string()
}

/// `{"v":1,"e":<epoch>,"n":<24-byte nonce>,"c":<ciphertext>}`, both base64url; `e` is left out for the first key.
#[cfg(test)]
pub fn seal(key: &str, body: &str, crew: Option<&str>) -> Option<String> {
    seal_at(key, 0, &Sealed { body: body.into(), crew: crew.map(Into::into), ..Default::default() })
}

fn seal_at(key: &str, epoch: u32, s: &Sealed) -> Option<String> {
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let plain = serde_json::to_vec(s).ok()?;
    let sealed = cipher(key)?.encrypt(&nonce, plain.as_slice()).ok()?;
    let mut env = json!({ "v": 1, "n": B64.encode(nonce), "c": B64.encode(sealed) });
    if epoch > 0 {
        env["e"] = json!(epoch);
    }
    Some(env.to_string())
}

/// Seal with the group's current key, carrying our public key.
fn seal_link(link: &mut Link, mut s: Sealed) -> Option<String> {
    s.pk = Some(my_public(link));
    seal_at(&link.key, link.epoch, &s)
}

fn event_sealed(ev: &Event) -> Sealed {
    Sealed { body: event_line("", ev, ""), event: Some(ev.clone()), ..Default::default() }
}

/// Which key a sealed body says it used.
fn epoch_of(sealed: &str) -> u32 {
    serde_json::from_str::<Value>(sealed).ok().and_then(|v| v["e"].as_u64()).map(|e| e as u32).unwrap_or(0)
}

/// The key for an epoch, if we have it.
fn key_for(link: &Link, epoch: u32) -> Option<&str> {
    if epoch == link.epoch { Some(&link.key) } else { link.old_keys.get(&epoch).map(String::as_str) }
}

// ── Each person's own key, for passing on a new group key ─────────────────

use x25519_dalek::{PublicKey, StaticSecret};

fn bytes32(b64: &str) -> Option<[u8; 32]> {
    B64.decode(b64).ok()?.try_into().ok()
}

fn secret_of(link: &mut Link) -> StaticSecret {
    if let Some(b) = bytes32(&link.secret) {
        return StaticSecret::from(b);
    }
    let s = StaticSecret::from(<[u8; 32]>::from(XChaCha20Poly1305::generate_key(&mut OsRng)));
    link.secret = B64.encode(s.to_bytes());
    s
}

fn my_public(link: &mut Link) -> String {
    B64.encode(PublicKey::from(&secret_of(link)).as_bytes())
}

/// The key that seals a group key between two people: both sides get the same one.
/// Tied to the room and epoch, so a sealed key can't be replayed elsewhere.
fn pair_cipher(mine: &StaticSecret, theirs: &str, room_id: &str, epoch: u32) -> Option<XChaCha20Poly1305> {
    use sha2::{Digest, Sha256};
    let shared = mine.diffie_hellman(&PublicKey::from(bytes32(theirs)?));
    if !shared.was_contributory() {
        return None;
    }
    let mut h = Sha256::new();
    h.update(b"zwork group key v1\0");
    h.update(shared.as_bytes());
    h.update(room_id.as_bytes());
    h.update(epoch.to_le_bytes());
    XChaCha20Poly1305::new_from_slice(h.finalize().as_slice()).ok()
}

fn wrap_key(mine: &StaticSecret, theirs: &str, room_id: &str, epoch: u32, key: &str) -> Option<String> {
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let c = pair_cipher(mine, theirs, room_id, epoch)?.encrypt(&nonce, B64.decode(key).ok()?.as_slice()).ok()?;
    Some(format!("{}.{}", B64.encode(nonce), B64.encode(c)))
}

fn unwrap_key(mine: &StaticSecret, theirs: &str, room_id: &str, epoch: u32, wrapped: &str) -> Option<String> {
    let (n, c) = wrapped.split_once('.')?;
    let n = B64.decode(n).ok().filter(|n| n.len() == 24)?;
    let key = pair_cipher(mine, theirs, room_id, epoch)?.decrypt(XNonce::from_slice(&n), B64.decode(c).ok()?.as_slice()).ok()?;
    (key.len() == 32).then(|| B64.encode(key))
}

/// A new key for everyone listed (whose public key we know), sealed to each.
fn make_grant(link: &mut Link, epoch: u32, key: &str, people: &[String]) -> Grant {
    let mine = secret_of(link);
    let to = people
        .iter()
        .filter(|u| **u != link.me)
        .filter_map(|u| Some((u.clone(), wrap_key(&mine, link.pubs.get(u)?, &link.room_id, epoch, key)?)))
        .collect();
    Grant { e: epoch, to }
}

/// Take a key passed to us in a grant from `author`. True if it's one we didn't have.
fn take_grant(link: &mut Link, author: &str, author_pk: Option<&str>, g: &Grant) -> bool {
    if key_for(link, g.e).is_some() {
        return false;
    }
    let Some(wrapped) = g.to.get(&link.me) else { return false };
    // The sender's key as we first learned it; their message carries it if this is the first.
    let Some(theirs) = link.pubs.get(author).cloned().or(author_pk.map(String::from)) else { return false };
    let Some(key) = unwrap_key(&secret_of(link), &theirs, &link.room_id, g.e, wrapped) else { return false };
    if g.e > link.epoch {
        link.old_keys.insert(link.epoch, std::mem::replace(&mut link.key, key));
        link.epoch = g.e;
    } else {
        link.old_keys.insert(g.e, key);
    }
    true
}

/// The text and crew name in a sealed body, or None if it doesn't open.
#[cfg(test)]
pub fn open(key: &str, sealed: &str) -> Option<(String, Option<String>)> {
    open_sealed(key, sealed).map(|s| (s.body, s.crew))
}

fn open_sealed(key: &str, sealed: &str) -> Option<Sealed> {
    let env: Value = serde_json::from_str(sealed).ok()?;
    let nonce = B64.decode(env["n"].as_str()?).ok()?;
    if env["v"] != 1 || nonce.len() != 24 {
        return None;
    }
    let plain = cipher(key)?.decrypt(XNonce::from_slice(&nonce), B64.decode(env["c"].as_str()?).ok()?.as_slice()).ok()?;
    serde_json::from_slice(&plain).ok()
}

/// `(code, key, epoch)` from an invite link: the key and its epoch are in the `#k=…&e=…` part.
pub fn split_invite(link: &str) -> (&str, Option<&str>, u32) {
    let (code, frag) = link.trim().split_once('#').unwrap_or((link.trim(), ""));
    let key = frag.split('&').find_map(|p| p.strip_prefix("k=")).filter(|k| cipher(k).is_some());
    let epoch = frag.split('&').find_map(|p| p.strip_prefix("e=")).and_then(|e| e.parse().ok()).unwrap_or(0);
    (code, key, epoch)
}

// ── What to send and what to add (pure, tested) ───────────────────────────

/// A local message to post to the room.
#[derive(Debug, PartialEq)]
pub struct Outgoing {
    pub id: String,
    pub body: String,
    pub crew_name: Option<String>,
}

/// The local rows the room hasn't got, in order, plus rows to mark seen without
/// sending (notices, empty replies). A crew reply waits while the chat is still
/// answering, so a half-written reply is never sent, and nothing after it jumps ahead.
pub fn plan_push(
    messages: &[ChatMessage],
    seen: &HashSet<String>,
    answering: bool,
    crew_name: impl Fn(&str) -> Option<String>,
) -> (Vec<Outgoing>, Vec<String>) {
    let (mut send, mut skip) = (Vec::new(), Vec::new());
    for m in messages.iter().filter(|m| !seen.contains(&m.id)) {
        let body = chatstore::content_to_text(&m.content).trim().to_string();
        let from_room = m.speaker.starts_with(SPEAKER_PREFIX);
        match m.role.as_str() {
            "user" if !from_room && !body.is_empty() => {
                send.push(Outgoing { id: m.id.clone(), body: clip(&body), crew_name: None })
            }
            "assistant" if !from_room => {
                if answering {
                    break;
                }
                match crew_name(&m.speaker) {
                    Some(name) if !body.is_empty() => {
                        send.push(Outgoing { id: m.id.clone(), body: clip(&body), crew_name: Some(name) })
                    }
                    _ => skip.push(m.id.clone()),
                }
            }
            _ => skip.push(m.id.clone()),
        }
    }
    (send, skip)
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_CHARS).collect()
}

/// A message from the room, as the cloud sends it.
#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct RoomMessage {
    pub id: i64,
    pub author_id: String,
    #[serde(default)]
    pub author_name: String,
    pub crew_name: Option<String>,
    pub client_id: String,
    pub body: String,
    /// Set once opened, for a change to the group.
    #[serde(skip)]
    pub event: Option<Event>,
}

/// How a room message lands here: None when it's our own, already in the chat.
/// Otherwise (role, speaker).
pub fn incoming_row(m: &RoomMessage, me: &str, seen: &HashSet<String>) -> Option<(&'static str, String)> {
    if m.author_id == me && seen.contains(&m.client_id) {
        return None;
    }
    let who = if m.author_name.trim().is_empty() { "Someone" } else { m.author_name.trim() };
    Some(match &m.crew_name {
        Some(crew) => ("assistant", format!("{SPEAKER_PREFIX}{crew} ({who}'s crew)")),
        // Our own message from another device: ours, like any we type here.
        None if m.author_id == me => ("user", String::new()),
        None => ("user", format!("{SPEAKER_PREFIX}{who}")),
    })
}

/// Whether a message @mentions one of these names (full or first name, whole word).
pub fn mentions_any(names: &[String], text: &str) -> bool {
    let lower = text.to_lowercase();
    names.iter().any(|name| {
        let full = name.trim().to_lowercase();
        let first = full.split_whitespace().next().unwrap_or("").to_string();
        [full, first].iter().filter(|c| !c.is_empty()).any(|c| {
            let needle = format!("@{c}");
            lower.match_indices(&needle).any(|(at, _)| {
                !lower[at + needle.len()..].chars().next().is_some_and(char::is_alphanumeric)
            })
        })
    })
}

// ── Sync ──────────────────────────────────────────────────────────────────

fn crew_names(chat: &chatstore::Chat) -> Vec<String> {
    chat.crew_ids.iter().filter_map(|id| crate::crewstore::get(id)).map(|m| m.name).collect()
}

/// Add a row from the room. `append_message_as` drops the speaker on user rows, so this writes it directly.
fn add_row(chat_id: &str, role: &str, text: &str, speaker: String) -> Option<ChatMessage> {
    let _lock = chatstore::chat_lock();
    let mut chat = chatstore::get(chat_id)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let row = ChatMessage {
        id: uuid::Uuid::new_v4().to_string(),
        role: role.into(),
        content: json!(text),
        created_at: now,
        activities: Vec::new(),
        tool_trace: Vec::new(),
        usage: None,
        spend: None,
        speaker,
    };
    chat.messages.push(row.clone());
    chat.updated_at = now;
    chatstore::save(&chat);
    Some(row)
}

fn wake_crew(chat: &chatstore::Chat, row_id: &str) {
    let ctx = crate::crewgroup::SendCtx { model_id: chat.model.clone(), project_id: chat.project_id.clone(), ..Default::default() };
    crate::crewgroup::answer(&chat.id, row_id, ctx);
}

/// What one sync round ended with.
#[derive(Debug, PartialEq)]
pub enum Synced {
    Ok,
    /// The room is gone or we were removed: the link was dropped.
    Gone,
    /// The local chat was deleted: we left the room.
    ChatDeleted,
    Failed(CloudError),
}

/// Bring one linked chat and its room into step. Call with the gate held.
pub async fn sync_link(cloud: &Cloud, mut link: Link) -> Synced {
    let Some(chat) = chatstore::get(&link.chat_id) else {
        let _ = cloud.call(reqwest::Method::DELETE, &format!("/{}/members/me", link.room_id), None).await;
        drop_link(&link.chat_id);
        return Synced::ChatDeleted;
    };
    let result = push(cloud, &chat, &mut link).await;
    if result == Synced::Gone {
        return result;
    }

    // Down: what everyone else said.
    let names = crew_names(&chat);
    loop {
        let page = match cloud.call(reqwest::Method::GET, &format!("/{}/messages?after={}&limit={PAGE}", link.room_id, link.after), None).await {
            Ok(v) => v,
            Err(CloudError::Refused(404, _)) => {
                drop_link(&link.chat_id);
                add_row(&link.chat_id, "system", "You're no longer in this shared group. New messages stay on this computer.", String::new());
                return Synced::Gone;
            }
            Err(e) => {
                update_link(&link);
                return Synced::Failed(e);
            }
        };
        if let Some(me) = page.get("me").and_then(Value::as_str) {
            link.me = me.to_string();
        }
        let msgs: Vec<RoomMessage> = serde_json::from_value(page.get("messages").cloned().unwrap_or(Value::Null)).unwrap_or_default();
        let unstuck = take(&mut link, &chat, &names, &msgs);
        // Save as we go, so a crash never adds a message twice.
        update_link(&link);
        // A held message stops the page; a key that just came means read on from it.
        if !unstuck && (msgs.len() < PAGE || link.waiting != 0) {
            break;
        }
    }
    result
}

/// What to do with one room message once its key is sorted out.
#[derive(Debug, PartialEq)]
enum Step {
    /// Hold it, and everything after it: its key hasn't come yet.
    Hold,
    /// Nothing to show: a key passed on, or a message from before we had any key.
    Skip,
    /// The key we were waiting for came: fetch again from `after`.
    Unstuck,
    Show(RoomMessage),
}

/// Open one room message and keep the key bookkeeping: people's public keys, new
/// keys passed to us, who's gone, who's asking for the key. Moves `after` past it
/// unless it's held. No disk or network (tested).
fn read_one(link: &mut Link, m: &RoomMessage) -> Step {
    let e = epoch_of(&m.body);
    let mut sealed = key_for(link, e).and_then(|k| open_sealed(k, &m.body));
    if sealed.is_none() && e > link.epoch {
        // Joined by a link without its epoch: our key may be this newer one.
        if let Some(s) = open_sealed(&link.key, &m.body) {
            link.epoch = e;
            sealed = Some(s);
        }
    }
    let ours = m.author_id == link.me;
    if let (Some(s), false) = (&sealed, ours) {
        if link.removed.contains(&m.author_id) && !back_in(link, &m.author_id, s, e) {
            // Removed, and back with a link from before: nothing they send counts.
            link.kick.insert(m.author_id.clone());
            if link.waiting == 0 {
                link.after = m.id;
            }
            return Step::Skip;
        }
    }
    if let (Some(s), false) = (&sealed, ours) {
        if let Some(pk) = s.pk.as_ref().filter(|pk| bytes32(pk).is_some()) {
            link.pubs.entry(m.author_id.clone()).or_insert_with(|| pk.clone());
        }
        if let Some(g) = &s.grant {
            if !link.gone.contains_key(&m.author_id) && take_grant(link, &m.author_id, s.pk.as_deref(), g) && link.waiting != 0 {
                link.waiting = 0;
                return Step::Unstuck;
            }
        }
    }
    if link.waiting != 0 {
        return Step::Hold;
    }
    let Some(s) = sealed else {
        if e > link.epoch && e > link.no_key {
            link.waiting = m.id;
            link.want = link.want.max(e);
            return Step::Hold;
        }
        link.after = m.id;
        if e < link.old_keys.keys().next().copied().unwrap_or(link.epoch) {
            return Step::Skip; // sent before we were given any key
        }
        return Step::Show(RoomMessage { body: UNREADABLE.into(), crew_name: None, event: None, ..m.clone() });
    };
    link.after = m.id;
    if let Some(ev) = &s.event {
        let author = m.author_id.clone();
        match ev.kind.as_str() {
            "key" | "rekey" => {
                if ev.kind == "key" && !ours {
                    link.asks.insert(author, e);
                }
                return Step::Skip;
            }
            "left" if !ours => {
                link.gone.insert(author, link.epoch);
                link.rekey = true;
            }
            "removed" if !ev.user.is_empty() => {
                // The key it was sent with: ours may be newer by now, and a link made since then is good.
                let gone = link.gone.entry(ev.user.clone()).or_insert(e);
                *gone = (*gone).max(e);
                link.removed.insert(ev.user.clone());
            }
            // Back with a link made after they went: they have the new key, so they're in again.
            "joined" if link.gone.get(&author).is_some_and(|g| e > *g) => {
                link.gone.remove(&author);
                link.removed.remove(&author);
                link.kick.remove(&author); // they may have tried the old link first
            }
            _ => {}
        }
    }
    Step::Show(RoomMessage { body: s.body, crew_name: s.crew, event: s.event, ..m.clone() })
}

/// A removed person's "joined", sealed with a key made after they were removed: they
/// were invited again.
fn back_in(link: &Link, author: &str, s: &Sealed, e: u32) -> bool {
    s.event.as_ref().is_some_and(|ev| ev.kind == "joined") && link.gone.get(author).is_some_and(|g| e > *g)
}

/// Add the room's messages to the local chat; ours and ones already here are skipped.
/// True when a key we were waiting for came: the caller fetches again from `after`.
fn take(link: &mut Link, chat: &chatstore::Chat, names: &[String], msgs: &[RoomMessage]) -> bool {
    for m in msgs {
        if m.id <= link.after {
            continue;
        }
        let m = &match read_one(link, m) {
            Step::Hold | Step::Skip => continue,
            Step::Unstuck => return true,
            Step::Show(m) => m,
        };
        if let Some(ev) = &m.event {
            if m.author_id == link.me && link.seen.contains(&m.client_id) {
                continue; // ours, already a line here
            }
            let who = if m.author_id == link.me { "You" } else if m.author_name.trim().is_empty() { "Someone" } else { m.author_name.trim() };
            if ev.kind == "renamed" && !ev.value.trim().is_empty() {
                chatstore::rename(&link.chat_id, &clip_title(&ev.value));
            }
            if let Some(row) = add_row(&link.chat_id, "system", &event_line(who, ev, &link.me), String::new()) {
                link.seen.insert(row.id);
            }
            continue;
        }
        let Some((role, speaker)) = incoming_row(m, &link.me, &link.seen) else { continue };
        let from_person = role == "user" && !speaker.is_empty();
        if let Some(row) = add_row(&link.chat_id, role, &m.body, speaker) {
            link.seen.insert(row.id.clone());
            if from_person && mentions_any(names, &m.body) {
                wake_crew(chat, &row.id);
            }
        }
    }
    false
}

fn clip_title(s: &str) -> String {
    s.trim().chars().take(200).collect()
}

pub fn is_shared(chat_id: &str) -> bool {
    load_links().iter().any(|l| l.chat_id == chat_id)
}

/// Tell the room about a change made here. `row_id` is its line in our thread, so
/// its echo isn't added twice. Best effort: a group that misses it still works.
async fn announce_with(cloud: &Cloud, link: &mut Link, row_id: &str, ev: &Event) {
    let Some(sealed) = seal_link(link, event_sealed(ev)) else { return };
    link.seen.insert(row_id.to_string());
    if let Err(e) = post_sealed(cloud, link, row_id, sealed).await {
        tracing::warn!("could not tell the group about a change: {e:?}");
    }
}

async fn post_sealed(cloud: &Cloud, link: &Link, client_id: &str, sealed: String) -> Result<Value, CloudError> {
    let body = json!({ "client_id": client_id, "body": sealed });
    cloud.call(reqwest::Method::POST, &format!("/{}/messages", link.room_id), Some(body)).await
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The room as the cloud has it now: its owner and its members' ids.
async fn room_now(cloud: &Cloud, room_id: &str) -> Option<(String, Vec<String>)> {
    let v = cloud.call(reqwest::Method::GET, &format!("/{room_id}"), None).await.ok()?;
    let members = v["room"]["members"].as_array()?.iter().filter_map(|m| m["user_id"].as_str().map(String::from)).collect();
    Some((v["room"]["owner_id"].as_str()?.to_string(), members))
}

/// After someone leaves or is removed, the group's owner makes a new key and passes
/// it to everyone still in, sealed to each. Others leave it to the owner. Tried each
/// round until it's done; offline, it waits.
async fn change_key(cloud: &Cloud, link: &mut Link) {
    let Some((owner, members)) = room_now(cloud, &link.room_id).await else { return };
    if link.gone.contains_key(&owner) {
        return; // the owner is on their way out; the next person in takes over
    }
    if owner != link.me {
        link.rekey = false;
        return;
    }
    let Some((sealed, key)) = new_key_message(link, &members) else { return };
    let id = uuid::Uuid::new_v4().to_string();
    if post_sealed(cloud, link, &id, sealed).await.is_ok() {
        link.seen.insert(id);
        use_key(link, key);
    }
}

/// A new key, and the message that passes it to the members not gone, sealed with
/// the key they all have now; only they can open the new key inside.
fn new_key_message(link: &mut Link, members: &[String]) -> Option<(String, String)> {
    let people: Vec<String> = members.iter().filter(|u| !link.gone.contains_key(*u)).cloned().collect();
    let (epoch, key) = (link.epoch + 1, new_key());
    let grant = make_grant(link, epoch, &key, &people);
    let sealed = seal_link(link, Sealed { grant: Some(grant), ..event_sealed(&Event::new("rekey", "")) })?;
    Some((sealed, key))
}

/// Start sending with the next key; the old one is kept for earlier messages.
fn use_key(link: &mut Link, key: String) {
    link.old_keys.insert(link.epoch, std::mem::replace(&mut link.key, key));
    link.epoch += 1;
    link.rekey = false;
}

/// The owner passes the current key to people still in the group who ask for it
/// (they missed the change, or joined with an older link). Never to anyone who went.
async fn answer_asks(cloud: &Cloud, link: &mut Link) {
    let Some((owner, members)) = room_now(cloud, &link.room_id).await else { return };
    let asks = std::mem::take(&mut link.asks);
    if owner != link.me {
        return;
    }
    for (user, has) in asks {
        if !members.contains(&user) {
            continue;
        }
        let Some(sealed) = key_for_asker(link, &user, has) else { continue };
        let id = uuid::Uuid::new_v4().to_string();
        if post_sealed(cloud, link, &id, sealed).await.is_ok() {
            link.seen.insert(id);
        }
    }
}

/// The current key for someone who has epoch `has`, sealed to them and wrapped in the
/// key they have. None if they went, already have it, or we don't know their key.
fn key_for_asker(link: &mut Link, user: &str, has: u32) -> Option<String> {
    if has >= link.epoch || link.gone.contains_key(user) {
        return None;
    }
    let their_key = key_for(link, has)?.to_string();
    let (epoch, key) = (link.epoch, link.key.clone());
    let grant = make_grant(link, epoch, &key, &[user.to_string()]);
    if grant.to.is_empty() {
        return None;
    }
    let s = Sealed { grant: Some(grant), pk: Some(my_public(link)), ..event_sealed(&Event::new("rekey", "")) };
    seal_at(&their_key, has, &s)
}

/// The starter takes out again anyone removed who got back in with an old link. Quietly:
/// they were never given the new key, and the thread already says they were removed.
async fn kick_out(cloud: &Cloud, link: &mut Link) {
    let Some((owner, members)) = room_now(cloud, &link.room_id).await else { return };
    if owner != link.me {
        link.kick.clear();
        return;
    }
    for user in std::mem::take(&mut link.kick) {
        if !members.contains(&user) {
            continue;
        }
        match cloud.call(reqwest::Method::DELETE, &format!("/{}/members/{user}", link.room_id), None).await {
            Ok(_) | Err(CloudError::Refused(404, _)) => {}
            Err(_) => {
                link.kick.insert(user); // next round
            }
        }
    }
}

/// Keys first, each round: change the key if someone went, answer anyone asking for
/// it, ask for one we're missing, and stop waiting for one that isn't coming.
async fn keep_keys(cloud: &Cloud, link: &mut Link) {
    if !link.kick.is_empty() {
        kick_out(cloud, link).await;
    }
    if link.rekey {
        change_key(cloud, link).await;
    }
    if !link.asks.is_empty() {
        answer_asks(cloud, link).await;
    }
    if link.want > link.epoch && link.asked < link.want {
        let id = uuid::Uuid::new_v4().to_string();
        if let Some(sealed) = seal_link(link, event_sealed(&Event::new("key", ""))) {
            if post_sealed(cloud, link, &id, sealed).await.is_ok() {
                link.seen.insert(id);
                link.asked = link.want;
                link.asked_at = now_ms();
            }
        }
    }
    if link.waiting != 0 && link.asked >= link.want && now_ms().saturating_sub(link.asked_at) > WAIT_FOR_KEY.as_millis() as u64 {
        link.no_key = link.want;
        link.waiting = 0;
    }
}

/// `announce_with` for a shared chat, from outside a sync: takes the gate. Does nothing for a chat that isn't shared.
pub async fn announce(chat_id: String, row_id: String, ev: Event) {
    let Ok(cloud) = Cloud::from_settings() else { return };
    let _g = gate().lock().await;
    let Some(mut link) = load_links().into_iter().find(|l| l.chat_id == chat_id) else { return };
    announce_with(&cloud, &mut link, &row_id, &ev).await;
    update_link(&link);
}

/// Up: post what we said here that the room hasn't got. Ok, Failed (try again later, in order) or Gone.
async fn push(cloud: &Cloud, chat: &chatstore::Chat, link: &mut Link) -> Synced {
    if cipher(&link.key).is_none() {
        // Shared before encryption: leave that room rather than send anything readable.
        let _ = cloud.call(reqwest::Method::DELETE, &format!("/{}/members/me", link.room_id), None).await;
        drop_link(&link.chat_id);
        add_row(&link.chat_id, "system", "This group was shared before messages were end-to-end encrypted, so it's no longer shared. Invite people again to start an encrypted group.", String::new());
        return Synced::Gone;
    }
    keep_keys(cloud, link).await;
    let answering = crate::crewgroup::busy(&chat.id);
    let (send, skip) = plan_push(&chat.messages, &link.seen, answering, |speaker| {
        chat.crew_ids.iter().any(|id| id == speaker).then(|| crate::crewstore::get(speaker).map(|m| m.name)).flatten()
    });
    link.seen.extend(skip);
    for out in send {
        // Only the sealed text goes to the cloud; the crew name is inside it.
        let s = Sealed { body: out.body.clone(), crew: out.crew_name.clone(), ..Default::default() };
        let Some(sealed) = seal_link(link, s) else { return Synced::Failed(CloudError::Offline) };
        match post_sealed(cloud, link, &out.id, sealed).await {
            Ok(v) => {
                if let Some(me) = v.get("me").and_then(Value::as_str) {
                    link.me = me.to_string();
                }
                link.seen.insert(out.id);
            }
            Err(CloudError::Refused(404, _)) => {
                drop_link(&link.chat_id);
                add_row(&link.chat_id, "system", "You're no longer in this shared group. New messages stay on this computer.", String::new());
                return Synced::Gone;
            }
            Err(CloudError::Refused(400, _)) => {
                link.seen.insert(out.id);
                add_row(&link.chat_id, "system", "A message couldn't be shared with the group.", String::new());
            }
            // Offline, signed out or too fast: try again next round, in order.
            Err(e) => return Synced::Failed(e),
        }
    }
    Synced::Ok
}

/// Up, for every shared chat: post anything new. No network unless there's something to send.
async fn push_all() {
    if load_links().is_empty() {
        return;
    }
    let Ok(cloud) = Cloud::from_settings() else { return };
    let _g = gate().lock().await;
    for mut link in load_links() {
        let Some(chat) = chatstore::get(&link.chat_id) else {
            sync_link(&cloud, link).await; // leaves the room
            continue;
        };
        let before = link.clone();
        let result = push(&cloud, &chat, &mut link).await;
        if result != Synced::Gone && link != before {
            update_link(&link);
        }
        if before.waiting != 0 && link.waiting == 0 && result == Synced::Ok {
            // Stopped waiting for a key: show what was held back.
            sync_link(&cloud, link).await;
        }
        if let Synced::Failed(CloudError::Offline | CloudError::SignedOut) = result {
            return; // the rest would fail the same way
        }
    }
}

async fn sync_all() {
    let links = load_links();
    if links.is_empty() {
        return;
    }
    let Ok(cloud) = Cloud::from_settings() else { return };
    let _g = gate().lock().await;
    for link in load_links() {
        if let Synced::Failed(CloudError::Offline | CloudError::SignedOut) = sync_link(&cloud, link).await {
            return; // the rest would fail the same way
        }
    }
}

/// Runs for the life of the app.
pub async fn sync_loop() {
    tokio::spawn(async {
        loop {
            push_all().await;
            tokio::time::sleep(PUSH_EVERY).await;
        }
    });
    // Catch up on start: the first connection replays everything after the oldest message we have.
    let mut since = load_links().iter().map(|l| l.after).min().unwrap_or(0);
    let (mut fails, mut caught_up) = (0usize, None::<std::time::Instant>);
    loop {
        let cloud = match Cloud::from_settings() {
            Ok(c) if !load_links().is_empty() => c,
            // No shared rooms, or signed out: no connection at all.
            _ => {
                let _ = tokio::time::timeout(Duration::from_secs(30), links_changed().notified()).await;
                continue;
            }
        };
        let connected = listen(&cloud, &mut since).await;
        if connected {
            fails = 0;
        } else if caught_up.is_none_or(|t| t.elapsed() >= CATCH_UP_EVERY) {
            sync_all().await;
            caught_up = Some(std::time::Instant::now());
        }
        let wait = BACKOFF[fails.min(BACKOFF.len() - 1)] as f64 * rand::Rng::gen_range(&mut rand::thread_rng(), 0.8..1.2);
        if !connected {
            fails += 1;
        }
        tokio::time::sleep(Duration::from_secs_f64(wait)).await;
    }
}

/// A message event from the cloud's stream.
#[derive(Deserialize, Debug, PartialEq)]
pub struct StreamEvent {
    pub room_id: String,
    pub message: RoomMessage,
}

/// One Server-Sent Events block: the `message` event in it, if any. Heartbeats and other events give None.
pub fn parse_event(block: &str) -> Option<StreamEvent> {
    let (mut event, mut data) = ("message", String::new());
    for line in block.lines() {
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => event = value,
            "data" => {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(value);
            }
            _ => {}
        }
    }
    if event != "message" {
        return None;
    }
    serde_json::from_str(&data).ok()
}

/// Hold the cloud's stream open and add each message as it comes, moving `since` along
/// so a reconnect replays only what was missed. Returns whether it connected at all.
pub async fn listen(cloud: &Cloud, since: &mut i64) -> bool {
    use futures_util::StreamExt;
    let resp = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .build()
        .unwrap_or_default()
        .get(format!("{}/rooms/stream?since={since}", cloud.base))
        .bearer_auth(&cloud.token)
        .header("accept", "text/event-stream")
        .send()
        .await;
    let Ok(resp) = resp.and_then(|r| r.error_for_status()) else { return false };
    let mut body = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let chunk = tokio::select! {
            c = tokio::time::timeout(STREAM_SILENCE, body.next()) => c,
            _ = links_changed().notified() => {
                if load_links().is_empty() {
                    return true; // the last shared room went: close the stream
                }
                continue;
            }
        };
        // Silent too long, closed by the cloud, or broken: the caller reconnects.
        let Ok(Some(Ok(bytes))) = chunk else { return true };
        buf.extend(bytes.iter().filter(|b| **b != b'\r'));
        while let Some(end) = buf.windows(2).position(|w| w == b"\n\n") {
            let block: Vec<u8> = buf.drain(..end + 2).collect();
            if let Some(ev) = parse_event(&String::from_utf8_lossy(&block)) {
                *since = (*since).max(ev.message.id);
                take_event(ev).await;
            }
        }
    }
}

async fn take_event(ev: StreamEvent) {
    let _g = gate().lock().await;
    // A room not shared on this computer (joined elsewhere, or left here) is skipped.
    let Some(mut link) = load_links().into_iter().find(|l| l.room_id == ev.room_id) else { return };
    // A deleted chat is handled by the next push round, which leaves the room.
    let Some(chat) = chatstore::get(&link.chat_id) else { return };
    let before = link.clone();
    let unstuck = take(&mut link, &chat, &crew_names(&chat), std::slice::from_ref(&ev.message));
    if link != before {
        update_link(&link);
    }
    if unstuck {
        // The key for what was held back came: fetch it now.
        if let Ok(cloud) = Cloud::from_settings() {
            sync_link(&cloud, link).await;
        }
    }
}

// ── Routes ────────────────────────────────────────────────────────────────

fn error(status: StatusCode, msg: &str) -> Response {
    (status, Json(json!({ "error": msg }))).into_response()
}

fn cloud_error(e: CloudError) -> Response {
    let status = match e {
        CloudError::SignedOut => StatusCode::UNAUTHORIZED,
        CloudError::Offline => StatusCode::BAD_GATEWAY,
        CloudError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        CloudError::Refused(s, _) => StatusCode::from_u16(s).unwrap_or(StatusCode::BAD_GATEWAY),
    };
    error(status, plain(&e))
}

macro_rules! cloud {
    () => {
        match Cloud::from_settings() {
            Ok(c) => c,
            Err(e) => return cloud_error(e),
        }
    };
}

/// The key rides in the `#` part, which browsers and servers never send on.
pub fn invite_link(code: &str, key: &str, epoch: u32) -> String {
    if epoch == 0 { format!("https://tryzwork.app/join/{code}#k={key}") } else { format!("https://tryzwork.app/join/{code}#k={key}&e={epoch}") }
}

#[derive(Deserialize)]
pub struct ShareBody {
    chat_id: String,
}

/// `POST /api/rooms/share {chat_id}` → `{ room_id, link, code, expires_at }`.
/// Shares a group chat (once) and makes a new invite link. Earlier messages stay here.
pub async fn share(Json(b): Json<ShareBody>) -> Response {
    let cloud = cloud!();
    share_with(&cloud, &b.chat_id).await
}

pub async fn share_with(cloud: &Cloud, chat_id: &str) -> Response {
    let _g = gate().lock().await;
    let Some(chat) = chatstore::get(chat_id) else { return error(StatusCode::NOT_FOUND, "That chat isn't there any more.") };
    // A room shared before encryption has no key: share this chat again as a new room.
    let link = match load_links().into_iter().find(|l| l.chat_id == chat_id && cipher(&l.key).is_some()) {
        Some(l) => l,
        None => {
            let room = match cloud.call(reqwest::Method::POST, "", Some(json!({ "title": chat.title }))).await {
                Ok(v) => v,
                Err(e) => return cloud_error(e),
            };
            let link = Link {
                chat_id: chat_id.into(),
                room_id: room["room"]["id"].as_str().unwrap_or_default().into(),
                me: room["me"].as_str().unwrap_or_default().into(),
                after: 0,
                // What was said before sharing stays private.
                seen: chat.messages.iter().map(|m| m.id.clone()).collect(),
                key: new_key(),
                ..Default::default()
            };
            update_link(&link);
            link
        }
    };
    match cloud.call(reqwest::Method::POST, &format!("/{}/invites", link.room_id), None).await {
        Ok(v) => {
            let code = v["invite"]["code"].as_str().unwrap_or_default();
            Json(json!({ "room_id": link.room_id, "code": code, "link": invite_link(code, &link.key, link.epoch), "expires_at": v["invite"]["expires_at"] })).into_response()
        }
        Err(e) => cloud_error(e),
    }
}

#[derive(Deserialize)]
pub struct JoinBody {
    code: String,
}

/// `POST /api/rooms/join {code}` (the link or the bare code) → `{ chat_id }`.
pub async fn join(Json(b): Json<JoinBody>) -> Response {
    let cloud = cloud!();
    join_with(&cloud, &b.code).await
}

pub async fn join_with(cloud: &Cloud, code: &str) -> Response {
    if code.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "Paste the invite link you were sent.");
    }
    let (code, Some(key), epoch) = split_invite(code) else {
        return error(StatusCode::BAD_REQUEST, "This invite link is missing its last part, the key that opens the messages. Ask for the whole link again.");
    };
    let _g = gate().lock().await;
    let v = match cloud.call(reqwest::Method::POST, "/join", Some(json!({ "code": code }))).await {
        Ok(v) => v,
        Err(e) => return cloud_error(e),
    };
    let room_id = v["room"]["id"].as_str().unwrap_or_default().to_string();
    if let Some(l) = load_links().into_iter().find(|l| l.room_id == room_id) {
        if removed_before(&l, epoch) {
            // Still holding the chat from before we were removed: keep it, but the old link doesn't let us back in.
            let _ = cloud.call(reqwest::Method::DELETE, &format!("/{}/members/me", l.room_id), None).await;
            return cloud_error(refusal(410, "invite_expired".into()));
        }
        if chatstore::get(&l.chat_id).is_some() {
            return Json(json!({ "chat_id": l.chat_id, "room": v["room"] })).into_response();
        }
    }
    let chat = chatstore::create(v["room"]["title"].as_str().unwrap_or("Group chat"), "", "");
    let link = Link { chat_id: chat.id.clone(), room_id, me: v["me"].as_str().unwrap_or_default().into(), key: key.into(), epoch, ..Default::default() };
    update_link(&link);
    // The history arrives now, not on the next tick.
    sync_link(cloud, link).await;
    if load_links().into_iter().find(|l| l.chat_id == chat.id).is_some_and(|l| removed_before(&l, epoch)) {
        // We were removed after this link was made: it doesn't let us back in.
        let _ = cloud.call(reqwest::Method::DELETE, &format!("/{}/members/me", v["room"]["id"].as_str().unwrap_or_default()), None).await;
        drop_link(&chat.id);
        chatstore::delete(&chat.id);
        return cloud_error(refusal(410, "invite_expired".into()));
    }
    let ev = Event::new("joined", "");
    if let (Some(row), Some(mut link)) = (
        add_row(&chat.id, "system", &event_line("You", &ev, ""), String::new()),
        load_links().into_iter().find(|l| l.chat_id == chat.id),
    ) {
        announce_with(cloud, &mut link, &row.id, &ev).await;
        update_link(&link);
    }
    Json(json!({ "chat_id": chat.id, "room": v["room"] })).into_response()
}

/// The room's history says we were removed, and the link we joined with is from before that.
fn removed_before(link: &Link, link_epoch: u32) -> bool {
    link.gone.get(&link.me).is_some_and(|g| link_epoch <= *g)
}

/// `GET /api/rooms` → `{ rooms: [{ chat_id, room_id, me, room }] }`; `room` (title,
/// members) is null while offline.
pub async fn list() -> Response {
    let links = load_links();
    let rooms: Vec<Value> = match Cloud::from_settings() {
        Ok(cloud) => cloud.call(reqwest::Method::GET, "", None).await.ok().and_then(|v| v["rooms"].as_array().cloned()).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let out: Vec<Value> = links
        .iter()
        .map(|l| {
            let room = rooms.iter().find(|r| r["id"].as_str() == Some(l.room_id.as_str())).cloned().unwrap_or(Value::Null);
            json!({ "chat_id": l.chat_id, "room_id": l.room_id, "me": l.me, "room": room })
        })
        .collect();
    Json(json!({ "rooms": out })).into_response()
}

/// `POST /api/rooms/:chat_id/leave`. The chat stays here, no longer shared.
pub async fn leave(Path(chat_id): Path<String>) -> Response {
    let cloud = cloud!();
    leave_with(&cloud, &chat_id).await
}

pub async fn leave_with(cloud: &Cloud, chat_id: &str) -> Response {
    let _g = gate().lock().await;
    let Some(mut link) = load_links().into_iter().find(|l| l.chat_id == chat_id) else {
        return error(StatusCode::NOT_FOUND, "This chat isn't shared.");
    };
    // Say goodbye while still in the room; our own line goes in once we're out.
    announce_with(cloud, &mut link, &uuid::Uuid::new_v4().to_string(), &Event::new("left", "")).await;
    match cloud.call(reqwest::Method::DELETE, &format!("/{}/members/me", link.room_id), None).await {
        Ok(_) | Err(CloudError::Refused(404, _)) => {
            drop_link(chat_id);
            add_row(chat_id, "system", "You left the group. Earlier messages stay on this computer.", String::new());
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => cloud_error(e),
    }
}

#[derive(Deserialize)]
pub struct RemoveBody {
    user_id: String,
    #[serde(default)]
    name: String,
}

/// `POST /api/rooms/:chat_id/remove {user_id, name}`: the group's owner takes someone out.
pub async fn remove(Path(chat_id): Path<String>, Json(b): Json<RemoveBody>) -> Response {
    let cloud = cloud!();
    remove_with(&cloud, &chat_id, &b.user_id, &b.name).await
}

pub async fn remove_with(cloud: &Cloud, chat_id: &str, user_id: &str, name: &str) -> Response {
    let user_id = user_id.trim();
    if user_id.is_empty() || user_id == "me" {
        return error(StatusCode::BAD_REQUEST, "Choose who to remove.");
    }
    let _g = gate().lock().await;
    let Some(mut link) = load_links().into_iter().find(|l| l.chat_id == chat_id) else {
        return error(StatusCode::NOT_FOUND, "This chat isn't shared.");
    };
    if user_id == link.me {
        return error(StatusCode::BAD_REQUEST, "To leave the group yourself, use Leave group.");
    }
    match cloud.call(reqwest::Method::DELETE, &format!("/{}/members/{user_id}", link.room_id), None).await {
        Ok(_) => {}
        Err(CloudError::Refused(403, _)) => return error(StatusCode::FORBIDDEN, "Only the person who started the group can remove people."),
        Err(e) => return cloud_error(e),
    }
    let name = if name.trim().is_empty() { "someone" } else { name.trim() };
    let ev = Event { kind: "removed".into(), value: name.into(), user: user_id.into() };
    link.gone.insert(user_id.into(), link.epoch);
    link.removed.insert(user_id.into());
    link.rekey = true;
    if let Some(row) = add_row(chat_id, "system", &event_line("You", &ev, &link.me), String::new()) {
        announce_with(cloud, &mut link, &row.id, &ev).await;
    }
    // A new key for everyone still in; if it can't go now, the next round tries again.
    change_key(cloud, &mut link).await;
    update_link(&link);
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
pub struct SendBody {
    text: String,
}

/// `POST /api/rooms/:chat_id/send {text}`: say something in a shared chat. Your
/// crew answers as in any group chat; a chat with no crew just sends. Never waits.
pub async fn send(Path(chat_id): Path<String>, Json(b): Json<SendBody>) -> Response {
    let text = b.text.trim();
    if text.is_empty() {
        return error(StatusCode::BAD_REQUEST, "Type a message first.");
    }
    if text.chars().count() > MAX_CHARS {
        return error(StatusCode::BAD_REQUEST, "That message is too long to send in a group chat. Shorten it and try again.");
    }
    if !load_links().iter().any(|l| l.chat_id == chat_id) {
        return error(StatusCode::NOT_FOUND, "This chat isn't shared.");
    }
    let Some(chat) = chatstore::get(&chat_id) else { return error(StatusCode::NOT_FOUND, "That chat isn't there any more.") };
    let Some(row) = add_row(&chat_id, "user", text, String::new()) else {
        return error(StatusCode::NOT_FOUND, "That chat isn't there any more.");
    };
    if !chat.crew_ids.is_empty() {
        wake_crew(&chat, &row.id);
    }
    Json(json!({ "message": row })).into_response()
}

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/rooms", get(list))
        .route("/api/rooms/share", post(share))
        .route("/api/rooms/join", post(join))
        .route("/api/rooms/:chat_id/leave", post(leave))
        .route("/api/rooms/:chat_id/remove", post(remove))
        .route("/api/rooms/:chat_id/send", post(send))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, role: &str, text: &str, speaker: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            role: role.into(),
            content: json!(text),
            created_at: 0,
            activities: Vec::new(),
            tool_trace: Vec::new(),
            usage: None,
            spend: None,
            speaker: speaker.into(),
        }
    }

    fn crew(speaker: &str) -> Option<String> {
        (speaker == "c1").then(|| "Ada".to_string())
    }

    #[test]
    fn push_sends_ours_in_order_and_holds_a_reply_being_written() {
        let msgs = vec![
            row("old", "user", "before sharing", ""),
            row("u1", "user", "hi all", ""),
            row("a1", "assistant", "on it", "c1"),
            row("s1", "system", "a notice", ""),
            row("r1", "user", "from Kim", "room:Kim"),
            row("r2", "assistant", "from Kim's crew", "room:Bo (Kim's crew)"),
            row("e1", "assistant", "", "c1"),
            row("u2", "user", "thanks", ""),
        ];
        let seen: HashSet<String> = ["old".to_string()].into();
        let (send, skip) = plan_push(&msgs, &seen, false, crew);
        assert_eq!(
            send,
            vec![
                Outgoing { id: "u1".into(), body: "hi all".into(), crew_name: None },
                Outgoing { id: "a1".into(), body: "on it".into(), crew_name: Some("Ada".into()) },
                Outgoing { id: "u2".into(), body: "thanks".into(), crew_name: None },
            ]
        );
        assert_eq!(skip, vec!["s1", "r1", "r2", "e1"]);

        // While the crew is still answering: up to the reply, nothing after it.
        let (send, _) = plan_push(&msgs, &seen, true, crew);
        assert_eq!(send.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), vec!["u1"]);

        // Long text is cut to what the room takes.
        let long = vec![row("l", "user", &"字".repeat(MAX_CHARS + 5), "")];
        assert_eq!(plan_push(&long, &HashSet::new(), false, crew).0[0].body.chars().count(), MAX_CHARS);
    }

    fn rm(author: &str, name: &str, crew: Option<&str>, client: &str) -> RoomMessage {
        RoomMessage { id: 1, author_id: author.into(), author_name: name.into(), crew_name: crew.map(str::to_string), client_id: client.into(), body: "x".into(), event: None }
    }

    #[test]
    fn stream_blocks_parse() {
        let m = r#"{"room_id":"R1","message":{"id":7,"author_id":"s","author_name":"Sam","crew_name":null,"client_id":"x","body":"hi"}}"#;
        assert_eq!(parse_event(&format!("event: message\nid: 7\ndata: {m}\n")).map(|e| (e.room_id, e.message.id)), Some(("R1".into(), 7)));
        assert_eq!(parse_event(&format!("data:{m}")).map(|e| e.message.body), Some("hi".into()));
        assert_eq!(parse_event(":ping\n"), None);
        assert_eq!(parse_event(&format!("event: other\ndata: {m}")), None);
    }

    #[test]
    fn a_missing_room_service_is_not_a_missing_room() {
        assert_eq!(refusal(404, String::new()), CloudError::Unavailable);
        assert_eq!(refusal(404, "room_not_found".into()), CloudError::Refused(404, "room_not_found".into()));
        assert_eq!(refusal(409, "room_full".into()), CloudError::Refused(409, "room_full".into()));
    }

    #[test]
    fn incoming_rows_say_who_wrote_them() {
        let seen: HashSet<String> = ["mine".to_string()].into();
        assert_eq!(incoming_row(&rm("me", "Sam", None, "mine"), "me", &seen), None);
        assert_eq!(incoming_row(&rm("me", "Sam", Some("Ada"), "mine"), "me", &seen), None);
        assert_eq!(incoming_row(&rm("me", "Sam", None, "other-device"), "me", &seen), Some(("user", String::new())));
        assert_eq!(incoming_row(&rm("kim", "Kim", None, "mine"), "me", &seen), Some(("user", "room:Kim".into())));
        assert_eq!(incoming_row(&rm("kim", "Kim", Some("Bo"), "k1"), "me", &seen), Some(("assistant", "room:Bo (Kim's crew)".into())));
        assert_eq!(incoming_row(&rm("kim", " ", None, "k2"), "me", &seen), Some(("user", "room:Someone".into())));
    }

    #[test]
    fn group_changes_read_as_lines_and_old_apps_still_get_words() {
        let removed = Event { kind: "removed".into(), value: "Kim".into(), user: "k".into() };
        assert_eq!(event_line("Kim", &Event::new("joined", ""), "s"), "Kim joined");
        assert_eq!(event_line("You", &Event::new("added", "Researcher"), ""), "You added Researcher");
        assert_eq!(event_line("Sam", &Event::new("removed_crew", "Max"), "k"), "Sam removed Max");
        assert_eq!(event_line("Sam", &removed, "s"), "Sam removed Kim");
        assert_eq!(event_line("Sam", &removed, "k"), "Sam removed you");
        assert_eq!(event_line("Kim", &Event::new("left", ""), "s"), "Kim left");
        // An app from before events reads the body as a message from that person.
        let key = new_key();
        let sealed = seal_at(&key, 0, &event_sealed(&Event::new("renamed", "Trip"))).unwrap();
        assert_eq!(open(&key, &sealed), Some(("renamed the group to \u{201c}Trip\u{201d}".into(), None)));
        let shown = |body: String| match read_one(&mut Link { key: key.clone(), ..Default::default() }, &RoomMessage { body, ..rm("k", "Kim", None, "c") }) {
            Step::Show(m) => m.event,
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(sealed), Some(Event::new("renamed", "Trip")));
        // A plain message has no event.
        assert_eq!(shown(seal(&key, "hi", None).unwrap()), None);
    }

    #[test]
    fn only_an_at_mention_wakes_our_crew() {
        let names = vec!["Ada Lovelace".to_string(), "Max".to_string()];
        assert!(mentions_any(&names, "@ada can you check"));
        assert!(mentions_any(&names, "hey @Ada Lovelace!"));
        assert!(mentions_any(&names, "ok @max."));
        assert!(!mentions_any(&names, "@maxine said hi"));
        assert!(!mentions_any(&names, "ada and max are great"));
        assert!(!mentions_any(&[], "@ada"));
    }

    // ── Against a stand-in cloud ──────────────────────────────────────────

    #[test]
    fn sealed_messages_open_only_with_their_key_and_unchanged() {
        let key = new_key();
        let sealed = seal(&key, "meet at 6", Some("Ada")).unwrap();
        assert!(!sealed.contains("meet") && !sealed.contains("Ada"));
        assert_eq!(open(&key, &sealed), Some(("meet at 6".into(), Some("Ada".into()))));
        assert_ne!(seal(&key, "meet at 6", None), seal(&key, "meet at 6", None), "a new nonce each time");
        // Changed on the way: one character of the ciphertext.
        let mut env: Value = serde_json::from_str(&sealed).unwrap();
        let c = env["c"].as_str().unwrap().to_string();
        env["c"] = json!(format!("{}{}", if c.starts_with('A') { 'B' } else { 'A' }, &c[1..]));
        assert_eq!(open(&key, &env.to_string()), None);
        // Another room's key, a plain message, a later version.
        assert_eq!(open(&new_key(), &sealed), None);
        assert_eq!(open(&key, "hello"), None);
        assert_eq!(open(&key, &sealed.replace("\"v\":1", "\"v\":2")), None);
        let m = RoomMessage { body: seal(&new_key(), "secret", None).unwrap(), ..rm("s", "Sam", None, "x") };
        let Step::Show(shown) = read_one(&mut Link { key: key.clone(), ..Default::default() }, &m) else { panic!() };
        assert_eq!(shown.body, UNREADABLE);
    }

    #[test]
    fn invite_links_carry_the_key_after_the_hash() {
        let key = new_key();
        let link = invite_link("abc", &key, 0);
        assert!(!link.contains("e="));
        assert_eq!(split_invite(&format!(" {link} ")), ("https://tryzwork.app/join/abc", Some(key.as_str()), 0));
        assert_eq!(split_invite("https://tryzwork.app/join/abc"), ("https://tryzwork.app/join/abc", None, 0));
        assert_eq!(split_invite("https://tryzwork.app/join/abc#k=short"), ("https://tryzwork.app/join/abc", None, 0));
        // After the key changed, the link says which one it is.
        let link = invite_link("abc", &key, 3);
        assert_eq!(split_invite(&link), ("https://tryzwork.app/join/abc", Some(key.as_str()), 3));
    }

    // ── Changing the key when someone goes ────────────────────────────────

    /// One person's side of a group: their link, with the group key and their own key.
    fn person(me: &str, key: &str) -> Link {
        let mut l = Link { room_id: "R1".into(), me: me.into(), key: key.into(), ..Default::default() };
        my_public(&mut l);
        l
    }

    /// A room message from `from`, sealed with their current key and carrying their public key.
    fn said(from: &mut Link, id: i64, s: Sealed) -> RoomMessage {
        let body = seal_link(from, s).unwrap();
        RoomMessage { id, author_id: from.me.clone(), author_name: from.me.clone(), crew_name: None, client_id: format!("c{id}"), body, event: None }
    }

    fn text(t: &str) -> Sealed {
        Sealed { body: t.into(), ..Default::default() }
    }

    fn body_of(step: Step) -> String {
        match step {
            Step::Show(m) => m.body,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_key_sealed_to_one_person_opens_only_for_them() {
        let (mut sam, mut kim, mut bo) = (person("s", ""), person("k", ""), person("b", ""));
        let (sam_pk, kim_pk) = (my_public(&mut sam), my_public(&mut kim));
        let key = new_key();
        let wrapped = wrap_key(&secret_of(&mut sam), &kim_pk, "R1", 1, &key).unwrap();
        assert!(!wrapped.contains(&key));
        assert_eq!(unwrap_key(&secret_of(&mut kim), &sam_pk, "R1", 1, &wrapped), Some(key));
        // Someone else, another room, another epoch: nothing.
        assert_eq!(unwrap_key(&secret_of(&mut bo), &sam_pk, "R1", 1, &wrapped), None);
        assert_eq!(unwrap_key(&secret_of(&mut kim), &sam_pk, "R2", 1, &wrapped), None);
        assert_eq!(unwrap_key(&secret_of(&mut kim), &sam_pk, "R1", 2, &wrapped), None);
        // A public key of all zeros would make the shared secret known to anyone.
        assert_eq!(wrap_key(&secret_of(&mut sam), &B64.encode([0u8; 32]), "R1", 1, "k"), None);
        // Our private key stays put once made.
        let before = sam.secret.clone();
        my_public(&mut sam);
        assert_eq!(sam.secret, before);
    }

    #[test]
    fn after_a_removal_the_new_key_reaches_everyone_but_the_removed_person() {
        let key0 = new_key();
        let (mut sam, mut kim, mut bo) = (person("s", &key0), person("k", &key0), person("b", &key0));
        // Everyone has said something, so everyone's public key is known.
        for (id, who) in [(1, &mut kim), (2, &mut bo)] {
            let m = said(who, id, text("hi"));
            assert_eq!(body_of(read_one(&mut sam, &m)), "hi");
        }
        for m in [said(&mut sam, 3, text("hey all"))] {
            body_of(read_one(&mut kim, &m));
            body_of(read_one(&mut bo, &m));
        }
        let kim_hi = said(&mut bo, 4, text("bo was here"));
        body_of(read_one(&mut kim, &kim_hi));

        // Sam removes Bo: Bo is gone, and the next key goes to the rest.
        let removed = said(&mut sam, 5, event_sealed(&Event { kind: "removed".into(), value: "Bo".into(), user: "b".into() }));
        assert!(matches!(read_one(&mut kim, &removed), Step::Show(_)));
        assert!(kim.gone.contains_key("b"));
        sam.gone.insert("b".into(), 0);
        let (rekey, key1) = new_key_message(&mut sam, &["s".into(), "k".into(), "b".into()]).unwrap();
        assert!(!rekey.contains(&key1));
        use_key(&mut sam, key1.clone());
        assert_eq!((sam.epoch, sam.key.as_str(), sam.old_keys.get(&0).map(String::as_str)), (1, key1.as_str(), Some(key0.as_str())));
        let rekey = RoomMessage { id: 6, author_id: "s".into(), author_name: "Sam".into(), crew_name: None, client_id: "c6".into(), body: rekey, event: None };
        assert_eq!(read_one(&mut kim, &rekey), Step::Skip, "nothing shows for it");
        assert_eq!((kim.epoch, kim.key.as_str()), (1, key1.as_str()));
        // Bo could still open the message that carried it, but the key inside isn't for Bo.
        assert_eq!(read_one(&mut bo, &rekey), Step::Skip);
        assert_eq!((bo.epoch, bo.key.as_str()), (0, key0.as_str()));

        // What Sam sends now: Kim reads it, Bo's old key doesn't open it.
        let after = said(&mut sam, 7, text("plans without bo"));
        assert!(after.body.contains("\"e\":1"));
        assert_eq!(body_of(read_one(&mut kim, &after)), "plans without bo");
        assert_eq!(open(&key0, &after.body), None);
        // Bo hasn't the key, waits for it, asks, and after a while gives up: it reads as unopened.
        assert_eq!(read_one(&mut bo, &after), Step::Hold);
        assert_eq!((bo.waiting, bo.want), (7, 1));
        bo.no_key = 1;
        bo.waiting = 0;
        assert_eq!(body_of(read_one(&mut bo, &after)), UNREADABLE);
        // Messages from before still open for those who were there: the old key is kept.
        assert_eq!(key_for(&kim, 0), Some(key0.as_str()));
        assert_eq!(open(&key0, &kim_hi.body).map(|o| o.0), Some("bo was here".into()));
    }

    #[test]
    fn someone_who_missed_the_new_key_asks_and_the_owner_passes_it_on() {
        let key0 = new_key();
        let (mut sam, mut lee) = (person("s", &key0), person("l", &key0));
        let hi = said(&mut lee, 1, text("hi"));
        body_of(read_one(&mut sam, &hi));
        body_of(read_one(&mut lee, &hi));
        // The key changed and the grant didn't name Lee (say Lee's key wasn't known yet).
        let key1 = new_key();
        use_key(&mut sam, key1.clone());
        let new = said(&mut sam, 2, text("new key now"));
        assert_eq!(read_one(&mut lee, &new), Step::Hold);
        assert_eq!(read_one(&mut lee, &said(&mut sam, 3, text("and this"))), Step::Hold, "everything after waits too");
        assert_eq!(lee.after, 1);
        // Lee asks; Sam sees the ask (nothing shows) and answers under Lee's key.
        let ask = said(&mut lee, 4, event_sealed(&Event::new("key", "")));
        assert_eq!(read_one(&mut sam, &ask), Step::Skip);
        assert_eq!(sam.asks.get("l"), Some(&0));
        let answer = key_for_asker(&mut sam, "l", 0).unwrap();
        assert_eq!(epoch_of(&answer), 0);
        // Not for someone who's gone, or who already has it.
        sam.gone.insert("x".into(), 0);
        assert_eq!(key_for_asker(&mut sam, "x", 0), None);
        assert_eq!(key_for_asker(&mut sam, "l", 1), None);
        let answer = RoomMessage { id: 5, author_id: "s".into(), author_name: "Sam".into(), crew_name: None, client_id: "c5".into(), body: answer, event: None };
        assert_eq!(read_one(&mut lee, &answer), Step::Unstuck);
        assert_eq!((lee.epoch, lee.key.as_str(), lee.waiting), (1, key1.as_str(), 0));
        assert_eq!(body_of(read_one(&mut lee, &new)), "new key now");
    }

    #[test]
    fn who_is_gone_and_who_is_back() {
        let key0 = new_key();
        let (mut sam, mut kim) = (person("s", &key0), person("k", &key0));
        let left = said(&mut kim, 1, event_sealed(&Event::new("left", "")));
        assert!(matches!(read_one(&mut sam, &left), Step::Show(_)));
        assert!(sam.rekey && sam.gone.contains_key("k"));
        // Our own "left" doesn't mark us gone.
        assert!(!kim.gone.contains_key("k"));
        // Gone people get no new key.
        let (msg, key1) = new_key_message(&mut sam, &["s".into(), "k".into()]).unwrap();
        use_key(&mut sam, key1.clone());
        assert!(!sam.rekey);
        let mut kim_after = kim.clone();
        let msg = RoomMessage { id: 2, author_id: "s".into(), author_name: "Sam".into(), crew_name: None, client_id: "c2".into(), body: msg, event: None };
        assert_eq!(read_one(&mut kim_after, &msg), Step::Skip);
        assert_eq!(kim_after.epoch, 0, "the new key wasn't sealed to Kim");
        // Kim comes back with a new invite (at the new key): in again.
        let mut kim2 = person("k", &key1);
        kim2.epoch = 1;
        let joined = said(&mut kim2, 3, event_sealed(&Event::new("joined", "")));
        assert!(matches!(read_one(&mut sam, &joined), Step::Show(_)));
        assert!(!sam.gone.contains_key("k"));
        // A newcomer at the new key skips what came before it, without an error line.
        let mut new = person("n", &key1);
        new.epoch = 1;
        assert_eq!(read_one(&mut new, &left), Step::Skip);
    }

    #[test]
    fn someone_removed_who_comes_back_with_an_old_link_is_not_let_in() {
        let key0 = new_key();
        let (mut sam, mut kim, mut bo) = (person("s", &key0), person("k", &key0), person("b", &key0));
        let hi = said(&mut bo, 1, text("hi"));
        body_of(read_one(&mut sam, &hi));
        body_of(read_one(&mut kim, &hi));
        // Sam removes Bo (as remove_with does), and says so.
        sam.gone.insert("b".into(), 0);
        sam.removed.insert("b".into());
        let removed = said(&mut sam, 2, event_sealed(&Event { kind: "removed".into(), value: "Bo".into(), user: "b".into() }));
        body_of(read_one(&mut kim, &removed));
        assert!(kim.removed.contains("b"));
        // Bo's own app sees it was removed after the link it has was made, so that link won't do.
        body_of(read_one(&mut bo, &removed));
        assert!(removed_before(&bo, 0));
        assert!(!removed_before(&bo, 1), "a link made after the removal is fine");
        assert!(!removed_before(&kim, 0));

        // An app that joins anyway: no line, nothing it sends counts, and the starter takes it out.
        let joined = said(&mut bo, 3, event_sealed(&Event::new("joined", "")));
        assert_eq!(read_one(&mut sam, &joined), Step::Skip);
        assert_eq!(read_one(&mut kim, &joined), Step::Skip);
        assert!(sam.kick.contains("b") && sam.gone.contains_key("b"));
        assert_eq!(read_one(&mut kim, &said(&mut bo, 4, text("i'm back"))), Step::Skip);
        assert_eq!(kim.after, 4);
        // A key Bo makes up and passes to Kim isn't taken.
        bo.pubs.insert("k".into(), my_public(&mut kim));
        let grant = make_grant(&mut bo, 5, &new_key(), &["k".into()]);
        assert_eq!(grant.to.len(), 1);
        let fake = said(&mut bo, 5, Sealed { grant: Some(grant), ..event_sealed(&Event::new("rekey", "")) });
        assert_eq!(read_one(&mut kim, &fake), Step::Skip);
        assert_eq!((kim.epoch, kim.key.as_str()), (0, key0.as_str()));
        // Asked back in with a new link (a newer key): in again.
        let key1 = new_key();
        let mut bo2 = person("b", &key1);
        bo2.epoch = 1;
        sam.old_keys.insert(0, std::mem::replace(&mut sam.key, key1.clone()));
        sam.epoch = 1;
        let back = said(&mut bo2, 6, event_sealed(&Event::new("joined", "")));
        assert!(matches!(read_one(&mut sam, &back), Step::Show(_)));
        assert!(!sam.removed.contains("b") && !sam.gone.contains_key("b"));
    }

    /// The starter reads its own "removed" back after it already made the next key.
    #[test]
    fn someone_removed_can_come_back_with_a_new_link_but_not_the_old_one() {
        let (key0, key1) = (new_key(), new_key());
        let mut sam = person("s", &key0);
        // As remove_with does: gone at the old key, the news sealed with it, then a new key.
        sam.gone.insert("b".into(), 0);
        sam.removed.insert("b".into());
        let removed = said(&mut sam, 1, event_sealed(&Event { kind: "removed".into(), value: "Bo".into(), user: "b".into() }));
        sam.old_keys.insert(0, std::mem::replace(&mut sam.key, key1.clone()));
        sam.epoch = 1;
        body_of(read_one(&mut sam, &removed));

        let mut old = person("b", &key0);
        let joined = said(&mut old, 2, event_sealed(&Event::new("joined", "")));
        assert_eq!(read_one(&mut sam, &joined), Step::Skip, "the old link stays shut");
        assert!(sam.kick.contains("b"));

        let mut new = person("b", &key1);
        new.epoch = 1;
        let joined = said(&mut new, 3, event_sealed(&Event::new("joined", "")));
        assert!(matches!(read_one(&mut sam, &joined), Step::Show(_)), "a new link lets them in");
        assert!(sam.kick.is_empty(), "nobody takes them out again");
        assert_eq!(body_of(read_one(&mut sam, &said(&mut new, 4, text("i'm back")))), "i'm back");
    }

    #[derive(Default)]
    struct FakeRoom {
        messages: Vec<Value>,
        /// Every request the relay got: path, query and body.
        received: Vec<String>,
        joined: bool,
        /// Message fetches, the polling way.
        fetches: usize,
        /// The `since` each stream connection asked for.
        streams: Vec<i64>,
    }

    type Fake = std::sync::Arc<std::sync::Mutex<FakeRoom>>;

    /// A cloud with one room, "R1", as Kim (`k`) sees it: just enough of the real API.
    async fn fake_cloud(state: Fake) -> String {
        use axum::extract::{Query, State};
        async fn post_msg(State(s): State<Fake>, Json(b): Json<Value>) -> Json<Value> {
            let mut s = s.lock().unwrap();
            let id = s.messages.len() as i64 + 1;
            let m = json!({ "id": id, "author_id": "k", "author_name": "Kim", "crew_name": b["crew_name"], "client_id": b["client_id"], "body": b["body"] });
            if !s.messages.iter().any(|x| x["client_id"] == b["client_id"]) {
                s.messages.push(m.clone());
            }
            Json(json!({ "me": "k", "message": m }))
        }
        async fn get_msgs(State(s): State<Fake>, Query(q): Query<std::collections::HashMap<String, String>>) -> Json<Value> {
            let after: i64 = q.get("after").and_then(|a| a.parse().ok()).unwrap_or(0);
            let mut s = s.lock().unwrap();
            s.fetches += 1;
            let msgs: Vec<&Value> = s.messages.iter().filter(|m| m["id"].as_i64().unwrap() > after).collect();
            Json(json!({ "me": "k", "messages": msgs }))
        }
        async fn join(State(s): State<Fake>) -> Json<Value> {
            s.lock().unwrap().joined = true;
            Json(json!({ "me": "k", "room": { "id": "R1", "title": "Trip" } }))
        }
        // Replays what's newer than `since`, with a heartbeat, then ends, as the real one does after a while.
        async fn stream(State(s): State<Fake>, Query(q): Query<std::collections::HashMap<String, String>>) -> Response {
            let since: i64 = q.get("since").and_then(|a| a.parse().ok()).unwrap_or(0);
            let mut s = s.lock().unwrap();
            s.streams.push(since);
            let mut body = String::from(":ping\n\n");
            for m in s.messages.iter().filter(|m| m["id"].as_i64().unwrap() > since) {
                body += &format!("event: message\r\nid: {}\r\ndata: {}\r\n\r\n", m["id"], json!({ "room_id": "R1", "message": m }));
            }
            ([("content-type", "text/event-stream")], body).into_response()
        }
        async fn record(State(s): State<Fake>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
            let (parts, body) = req.into_parts();
            let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
            s.lock().unwrap().received.push(format!("{} {}", parts.uri, String::from_utf8_lossy(&bytes)));
            next.run(axum::extract::Request::from_parts(parts, axum::body::Body::from(bytes))).await
        }
        let app = Router::new()
            .route("/api/rooms/stream", get(stream))
            .route("/api/rooms/join", post(join))
            .route("/api/rooms/R1/messages", get(get_msgs).post(post_msg))
            .layer(axum::middleware::from_fn_with_state(state.clone(), record))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}/api")
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn joining_brings_the_history_and_messages_go_both_ways() {
        let _env = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-rooms-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let key = new_key();
        let state = Fake::default();
        let sam = |id: i64, text: &str, crew: Option<&str>| {
            let m = json!({ "id": id, "author_id": "s", "author_name": "Sam", "crew_name": null, "client_id": format!("x{id}"), "body": seal(&key, text, crew).unwrap() });
            state.lock().unwrap().messages.push(m);
        };
        sam(1, "welcome", None);
        sam(2, "hi kim", Some("Ada"));
        let cloud = Cloud { base: fake_cloud(state.clone()).await, token: "t".into() };

        // A link without its key doesn't get as far as the cloud.
        let res = join_with(&cloud, "https://tryzwork.app/join/abc").await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(state.lock().unwrap().received.is_empty());

        let link = invite_link("abc", &key, 0);
        let res = join_with(&cloud, &link).await;
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap()).unwrap();
        let chat_id = body["chat_id"].as_str().unwrap().to_string();
        let chat = chatstore::get(&chat_id).unwrap();
        assert_eq!(chat.title, "Trip");
        let got: Vec<(&str, String, &str)> = chat.messages.iter().map(|m| (m.role.as_str(), chatstore::content_to_text(&m.content), m.speaker.as_str())).collect();
        assert_eq!(got, vec![("user", "welcome".into(), "room:Sam"), ("assistant", "hi kim".into(), "room:Ada (Sam's crew)"), ("system", "You joined".into(), "")]);
        // The others hear that Kim joined, sealed like any message.
        let joined = state.lock().unwrap().messages[2].clone();
        assert_eq!(open(&key, joined["body"].as_str().unwrap()), Some(("joined".into(), None)));

        // Joining again with the same link opens the same chat.
        let again = join_with(&cloud, &link).await;
        let again: Value = serde_json::from_slice(&axum::body::to_bytes(again.into_body(), 1 << 20).await.unwrap()).unwrap();
        assert_eq!(again["chat_id"], chat_id.as_str());

        // Kim writes; it goes up once, and its echo isn't added twice.
        let res = send(Path(chat_id.clone()), Json(SendBody { text: " thanks! ".into() })).await;
        assert_eq!(res.status(), StatusCode::OK);
        let link = load_links().into_iter().next().unwrap();
        assert_eq!(sync_link(&cloud, link).await, Synced::Ok);
        let link = load_links().into_iter().next().unwrap();
        assert_eq!(sync_link(&cloud, link).await, Synced::Ok);
        let room = state.lock().unwrap().messages.clone();
        assert_eq!(room.len(), 4);
        assert!(room[3]["crew_name"].is_null() && !room[3]["body"].as_str().unwrap().contains("thanks"));
        assert_eq!(open(&key, room[3]["body"].as_str().unwrap()), Some(("thanks!".into(), None)));
        assert_eq!(chatstore::get(&chat_id).unwrap().messages.len(), 4);

        // Sam answers; it arrives on the next round.
        sam(5, "see you", None);
        sync_link(&cloud, load_links().into_iter().next().unwrap()).await;
        let last = chatstore::get(&chat_id).unwrap().messages.last().cloned().unwrap();
        assert_eq!((chatstore::content_to_text(&last.content), last.speaker), ("see you".into(), "room:Sam".into()));

        // Sam again, while we listen: it comes over the stream, with no fetch.
        sam(6, "on my way", None);
        let fetches = state.lock().unwrap().fetches;
        let mut since = 4;
        assert!(listen(&cloud, &mut since).await);
        assert_eq!(state.lock().unwrap().fetches, fetches);
        let texts = |id: &str| chatstore::get(id).unwrap().messages.iter().map(|m| chatstore::content_to_text(&m.content)).collect::<Vec<_>>();
        assert_eq!(texts(&chat_id).last().map(String::as_str), Some("on my way"));
        assert_eq!(texts(&chat_id).len(), 6, "the replayed id 5 isn't added twice");
        assert_eq!(since, 6);

        // Reconnecting asks only for what came after the last one we got.
        sam(7, "missed it?", None);
        assert!(listen(&cloud, &mut since).await);
        assert_eq!(state.lock().unwrap().streams, vec![4, 6]);
        assert_eq!(texts(&chat_id)[5..], ["on my way".to_string(), "missed it?".to_string()]);
        assert_eq!(state.lock().unwrap().fetches, fetches);

        // One sealed with another key: it says so in place, and the thread goes on.
        let other = new_key();
        state.lock().unwrap().messages.push(json!({ "id": 8, "author_id": "s", "author_name": "Sam", "crew_name": null, "client_id": "x8", "body": seal(&other, "?", None).unwrap() }));
        sam(9, "still here", None);
        sync_link(&cloud, load_links().into_iter().next().unwrap()).await;
        assert_eq!(texts(&chat_id)[7..], [UNREADABLE.to_string(), "still here".to_string()]);

        // Sam renames the group and adds a crew member: lines in the thread, and the new name here too.
        for (id, ev) in [(10, Event::new("renamed", "Road trip")), (11, Event::new("added", "Researcher"))] {
            let m = json!({ "id": id, "author_id": "s", "author_name": "Sam", "crew_name": null, "client_id": format!("x{id}"), "body": seal_at(&key, 0, &event_sealed(&ev)).unwrap() });
            state.lock().unwrap().messages.push(m);
        }
        sync_link(&cloud, load_links().into_iter().next().unwrap()).await;
        let chat = chatstore::get(&chat_id).unwrap();
        assert_eq!(chat.title, "Road trip");
        let tail: Vec<(&str, String)> = chat.messages[9..].iter().map(|m| (m.role.as_str(), chatstore::content_to_text(&m.content))).collect();
        assert_eq!(tail, vec![("system", "Sam renamed the group to \u{201c}Road trip\u{201d}".into()), ("system", "Sam added Researcher".into())]);

        // The key never went to the relay.
        let received = state.lock().unwrap().received.clone();
        assert!(received.iter().any(|r| r.contains("/join")));
        assert!(received.iter().all(|r| !r.contains(&key) && !r.contains("thanks")), "{received:?}");

        // Deleting the chat here leaves the room and drops the link.
        chatstore::delete(&chat_id);
        assert_eq!(sync_link(&cloud, load_links().into_iter().next().unwrap()).await, Synced::ChatDeleted);
        assert!(load_links().is_empty());

        // A chat shared before encryption isn't written to; it stops being shared.
        let old = chatstore::create("Old", "", "");
        update_link(&Link { chat_id: old.id.clone(), room_id: "R0".into(), ..Default::default() });
        assert_eq!(sync_link(&cloud, load_links().remove(0)).await, Synced::Gone);
        assert!(load_links().is_empty());
        assert!(!state.lock().unwrap().received.iter().any(|r| r.contains("R0/messages")));

        match prev {
            Some(v) => std::env::set_var("ZWORK_HOME", v),
            None => std::env::remove_var("ZWORK_HOME"),
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}
