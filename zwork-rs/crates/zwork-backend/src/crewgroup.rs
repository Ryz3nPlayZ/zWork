//! Crew group chat: a chat with 1 to 4 crew members. Each message from the user
//! is answered by one member (the @named one, else the best fit, else the first),
//! plus at most two visible hand-offs: when a reply @mentions another member, that
//! member answers next. The choice and the limits live here, in code, not in a
//! prompt: a message never wakes everyone.
//!
//! Sending never waits. Every message is a row in the chat at once and joins a
//! per-chat queue; a background pump answers them in order, choosing the speaker and
//! checking the hourly cap when it is that message's turn, not when it was sent.

use crate::chatstore::ChatMessage;
use crate::crewstore::CrewMember;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

pub const MAX_MEMBERS: usize = 4;
/// Hand-offs after one user message: a reply that @mentions someone starts their turn, this many times at most.
/// Four is a short back-and-forth (A, B, A, B, A), enough for "talk to each other about X" to read like a chat.
pub const MAX_HANDOFFS: u8 = 4;
const HOUR_MS: u64 = 3_600_000;

/// Replies one group chat may get in an hour. `ZWORK_GROUP_REPLIES_PER_HOUR`
/// lowers it for tests.
pub fn replies_per_hour() -> usize {
    std::env::var("ZWORK_GROUP_REPLIES_PER_HOUR").ok().and_then(|v| v.parse().ok()).unwrap_or(20)
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 3)
        .map(str::to_string)
        .collect()
}

/// The member the user @-named, if any: the earliest mention wins, by full name or first name.
fn mentioned(members: &[CrewMember], message: &str) -> Option<usize> {
    let lower = message.to_lowercase();
    let mut best: Option<(usize, usize)> = None; // (position, member)
    for (i, m) in members.iter().enumerate() {
        let name = m.name.trim().to_lowercase();
        let first = name.split_whitespace().next().unwrap_or("").to_string();
        for candidate in [name.as_str(), first.as_str()] {
            if candidate.is_empty() {
                continue;
            }
            let needle = format!("@{candidate}");
            let mut from = 0;
            while let Some(p) = lower[from..].find(&needle) {
                let at = from + p;
                let end = at + needle.len();
                // A whole word: "@max" is not "@maxine".
                if !lower[end..].chars().next().is_some_and(|c| c.is_alphanumeric()) {
                    if best.is_none_or(|(pos, _)| at < pos) {
                        best = Some((at, i));
                    }
                    break;
                }
                from = end;
            }
        }
    }
    best.map(|(_, i)| i)
}

/// Who answers this message: the member named with @, else the one whose job
/// and apps share the most words with it, else whoever spoke last (you keep talking
/// to the same person, as in any group chat), else the first. Always exactly one.
/// A name without @ is someone being talked about ("ask droppy"), so it doesn't pick them.
pub fn pick_speaker(members: &[CrewMember], message: &str, last_speaker: Option<&str>) -> Option<usize> {
    if members.is_empty() {
        return None;
    }
    if let Some(i) = mentioned(members, message) {
        return Some(i);
    }
    let asked = words(message);
    let score = |m: &CrewMember| {
        let job = words(&format!("{} {}", m.instructions, m.apps.join(" ")));
        asked.iter().filter(|w| job.contains(w)).count()
    };
    let mut best = 0;
    for (i, m) in members.iter().enumerate().skip(1) {
        if score(m) > score(&members[best]) {
            best = i;
        }
    }
    if score(&members[best]) == 0 {
        if let Some(i) = last_speaker.and_then(|id| members.iter().position(|m| m.id == id)) {
            return Some(i);
        }
    }
    Some(best)
}

/// A reply without the "Name:" some models copy from how others' lines are labelled.
pub fn strip_own_name(name: &str, reply: &str) -> String {
    let t = reply.trim_start();
    let n = name.trim();
    if !n.is_empty() && t.len() > n.len() && t.is_char_boundary(n.len()) && t[..n.len()].eq_ignore_ascii_case(n) {
        if let Some(rest) = t[n.len()..].strip_prefix(':') {
            return rest.trim_start().to_string();
        }
    }
    reply.to_string()
}

/// The cap keeps a chat calm; it is not a cost limit. It counts the replies still in the chat,
/// so deleting or regenerating a reply gives that reply back.
/// Minutes until the chat may be answered again, when it has already had its
/// replies for this hour; None while it is under the cap.
pub fn minutes_until_next_reply(messages: &[ChatMessage], now_ms: u64, cap: usize) -> Option<u64> {
    let mut recent: Vec<u64> = messages
        .iter()
        .filter(|m| m.role == "assistant" && !m.speaker.is_empty() && now_ms.saturating_sub(m.created_at) < HOUR_MS)
        .map(|m| m.created_at)
        .collect();
    if recent.len() < cap.max(1) {
        return None;
    }
    recent.sort_unstable();
    // The oldest reply that still counts leaves the window first.
    let frees_at = recent[recent.len() - cap.max(1)] + HOUR_MS;
    Some(frees_at.saturating_sub(now_ms).div_ceil(60_000).max(1))
}

/// What the cap says to the user, in plain words.
pub fn cap_message(minutes: u64) -> String {
    format!(
        "This group has had a lot of replies this hour, so everyone is taking a break. Try again in {minutes} minute{}.",
        if minutes == 1 { "" } else { "s" }
    )
}

/// Added to the turn's trusted context for the chosen member.
pub fn style_note(speaker: &CrewMember, others: &[CrewMember]) -> String {
    let names: Vec<&str> = others.iter().filter(|m| m.id != speaker.id).map(|m| m.name.as_str()).collect();
    let with = if names.is_empty() { String::new() } else { format!(" The others in the chat are {}.", names.join(", ")) };
    format!(
        "## Group chat\nYou are {} in a group chat with the user.{with} Only you answer; never speak for anyone else. If someone else in the chat should take over, @mention them by name in your message, and only then. \
Text like a person: one or two short messages, usually under 15 words each, lowercase is fine, no markdown, lists or headers. \
Do not start your message with your name. If you need to do real work first, do it, then say the result in a line or two. \
Earlier messages from other members are labelled with their name.",
        speaker.name
    )
}

// ── The queue and the pump ────────────────────────────────────────────────

/// What a group turn needs besides the chat: who answers, and which user row it answers
/// (None for a hand-off, which answers the latest messages).
#[derive(Clone, Debug)]
pub struct GroupTurn {
    pub speaker: String,
    pub history_before: Option<String>,
}

/// The settings of the latest send, used for the turns that follow it.
#[derive(Clone, Default)]
pub struct SendCtx {
    pub model_id: String,
    pub project_id: String,
    pub plan_mode: bool,
    pub auto_approve: bool,
    pub artifact_mode: bool,
    pub web_search: bool,
    pub effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// The user row this answers (the row that started the chain, for a hand-off).
    pub row_id: String,
    pub text: String,
    /// 0 for a user message, 1 and 2 for hand-offs.
    pub depth: u8,
    /// A hand-off names who answers; None means choose by the rules.
    pub target: Option<String>,
    /// For a hand-off: the member whose reply mentioned the target.
    pub from: String,
}

#[derive(Default)]
pub struct State {
    pub queue: VecDeque<Job>,
    running: bool,
    replying: Vec<String>,
    ctx: Option<SendCtx>,
    /// How many times Stop was pressed; a turn that saw it change was stopped.
    stops: u64,
}

impl State {
    /// A user message waits behind everything already queued.
    pub fn push_user(&mut self, job: Job) {
        self.queue.push_back(job);
    }
    /// A hand-off is the next thing said, ahead of messages typed since.
    pub fn push_handoff(&mut self, job: Job) {
        self.queue.push_front(job);
    }
}

fn states() -> &'static Mutex<HashMap<String, State>> {
    static S: OnceLock<Mutex<HashMap<String, State>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn lock() -> std::sync::MutexGuard<'static, HashMap<String, State>> {
    states().lock().unwrap_or_else(|e| e.into_inner())
}

/// Crew ids of the members replying right now in this chat.
pub fn replying(chat_id: &str) -> Vec<String> {
    lock().get(chat_id).map(|s| s.replying.clone()).unwrap_or_default()
}

/// True while answers are being written or a message waits its turn.
pub fn busy(chat_id: &str) -> bool {
    lock().get(chat_id).is_some_and(|s| s.running || !s.queue.is_empty())
}

/// Clears a member's "replying" mark however the turn ends (done, stopped, crashed).
struct ReplyingMark(String, String);
impl ReplyingMark {
    fn new(chat_id: &str, member: &str) -> Self {
        lock().entry(chat_id.to_string()).or_default().replying.push(member.to_string());
        Self(chat_id.to_string(), member.to_string())
    }
}
impl Drop for ReplyingMark {
    fn drop(&mut self) {
        if let Some(st) = lock().get_mut(&self.0) {
            if let Some(i) = st.replying.iter().position(|m| *m == self.1) {
                st.replying.remove(i);
            }
        }
    }
}

/// If the pump dies mid-chain (a panic, an aborted task), the chat must not stay stuck "running".
/// A pump that ends normally disarms it, so it never wipes the flags of a newer pump.
struct PumpGuard(Option<String>);
impl Drop for PumpGuard {
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            if let Some(st) = lock().get_mut(&id) {
                st.running = false;
                st.replying.clear();
            }
        }
    }
}

/// What to do with the next job.
#[derive(Debug, PartialEq)]
pub enum Plan {
    /// Everyone left the crew.
    NoMembers,
    /// The hourly cap is reached; minutes until a reply frees up.
    Capped(u64),
    /// A hand-off to a member who has since left: nobody else steps in.
    Skip,
    /// Index into the members that answers.
    Speak(usize),
}

/// Decide, at the job's turn, who answers or why nobody does. The cap counts replies
/// in the chat, so hand-offs count like any other reply.
pub fn plan_job(messages: &[ChatMessage], members: &[CrewMember], job: &Job, now_ms: u64, cap: usize) -> Plan {
    if members.is_empty() {
        return Plan::NoMembers;
    }
    if let Some(min) = minutes_until_next_reply(messages, now_ms, cap) {
        return Plan::Capped(min);
    }
    if let Some(target) = &job.target {
        return members.iter().position(|m| &m.id == target).map_or(Plan::Skip, Plan::Speak);
    }
    // Who spoke last before this message: with no @ and no job match, they keep the conversation.
    let at = messages.iter().position(|m| m.id == job.row_id).unwrap_or(messages.len());
    let last = messages[..at].iter().rev().find(|m| m.role == "assistant" && !m.speaker.is_empty()).map(|m| m.speaker.as_str());
    Plan::Speak(pick_speaker(members, &job.text, last).unwrap_or(0))
}

/// The member a reply hands over to: the earliest @mention of someone other than the speaker,
/// while hand-offs remain. In a hand-off (someone asked this speaker), a reply that asks
/// a question back without naming anyone goes back to whoever asked: models often answer
/// "you think it holds?" without the @, and the other side should still get to reply.
pub fn next_handoff(members: &[CrewMember], speaker_id: &str, reply: &str, depth: u8, asked_by: &str) -> Option<usize> {
    if depth >= MAX_HANDOFFS {
        return None;
    }
    let others: Vec<CrewMember> = members.iter().filter(|m| m.id != speaker_id).cloned().collect();
    if let Some(at) = mentioned(&others, reply) {
        return members.iter().position(|m| m.id == others[at].id);
    }
    if depth > 0 && reply.contains('?') {
        return members.iter().position(|m| m.id != speaker_id && m.name == asked_by);
    }
    None
}

/// The members after adding `crew_id`, or what to tell the user.
pub fn added(ids: &[String], crew_id: &str) -> Result<Vec<String>, String> {
    if ids.iter().any(|i| i == crew_id) {
        return Err("That member is already in this group.".into());
    }
    if ids.len() >= MAX_MEMBERS {
        return Err(format!("A group chat can have up to {MAX_MEMBERS} members. Remove someone first."));
    }
    Ok(ids.iter().cloned().chain(std::iter::once(crew_id.to_string())).collect())
}

/// The members after removing `crew_id`, or what to tell the user. A group shared
/// with people can go down to no crew: the people are still in it.
pub fn removed(ids: &[String], crew_id: &str, shared: bool) -> Result<Vec<String>, String> {
    if !ids.iter().any(|i| i == crew_id) {
        return Err("That member isn't in this group.".into());
    }
    if ids.len() == 1 && !shared {
        return Err("A group chat needs at least one member. Add someone else first, or delete the chat.".into());
    }
    Ok(ids.iter().filter(|i| *i != crew_id).cloned().collect())
}

fn name_of(crew_id: &str) -> String {
    crate::crewstore::get(crew_id).map_or_else(|| "A member".to_string(), |m| m.name)
}

/// A crew group, or a group shared with people (which may have no crew).
fn group(chat_id: &str) -> Result<(crate::chatstore::Chat, bool), String> {
    let shared = crate::rooms::is_shared(chat_id);
    let chat = crate::chatstore::get(chat_id).filter(|c| shared || !c.crew_ids.is_empty()).ok_or("This isn't a group chat.")?;
    Ok((chat, shared))
}

/// Note a change in the thread ("You added Max") and, in a shared group, tell the people in it.
fn note_change(chat_id: &str, shared: bool, ev: crate::rooms::Event) {
    let Some(row) = crate::chatstore::append_message(chat_id, "system", json!(crate::rooms::event_line("You", &ev, ""))) else { return };
    if shared {
        tokio::spawn(crate::rooms::announce(chat_id.to_string(), row.id, ev));
    }
}

/// Add a member and note it in the thread ("You added Sam").
pub fn add_member(chat_id: &str, crew_id: &str) -> Result<crate::chatstore::Chat, String> {
    let (chat, shared) = group(chat_id)?;
    if crate::crewstore::get(crew_id).is_none() {
        return Err("That crew member no longer exists.".into());
    }
    let ids = added(&chat.crew_ids, crew_id)?;
    let chat = crate::chatstore::set_members(chat_id, ids).ok_or("Chat not found")?;
    note_change(chat_id, shared, crate::rooms::Event::new("added", &name_of(crew_id)));
    Ok(crate::chatstore::get(chat_id).unwrap_or(chat))
}

/// Remove a member and note it in the thread ("You removed Max").
pub fn remove_member(chat_id: &str, crew_id: &str) -> Result<crate::chatstore::Chat, String> {
    let (chat, shared) = group(chat_id)?;
    let ids = removed(&chat.crew_ids, crew_id, shared)?;
    let name = name_of(crew_id);
    let chat = crate::chatstore::set_members(chat_id, ids).ok_or("Chat not found")?;
    note_change(chat_id, shared, crate::rooms::Event::new("removed_crew", &name));
    Ok(crate::chatstore::get(chat_id).unwrap_or(chat))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn members_of(chat_id: &str) -> Vec<CrewMember> {
    crate::chatstore::get(chat_id)
        .map(|c| c.crew_ids.iter().filter_map(|id| crate::crewstore::get(id)).collect())
        .unwrap_or_default()
}

/// Put a user message in the chat and queue it for an answer. Returns the stored row.
pub fn send(chat_id: &str, text: &str, ctx: SendCtx) -> Option<ChatMessage> {
    // The row and the queue entry go in under one lock, so nothing reads the chat in between.
    let (row, start) = {
        let mut all = lock();
        let row = crate::chatstore::append_message(chat_id, "user", json!(text))?;
        crate::chatstore::set_model(chat_id, &ctx.model_id);
        let start = enqueue(&mut all, chat_id, &row, ctx);
        (row, start)
    };
    if start {
        tokio::spawn(pump(chat_id.to_string()));
    }
    Some(row)
}

/// Queue an answer to a user row already in the chat (regenerate): no new row is added.
pub fn answer(chat_id: &str, row_id: &str, ctx: SendCtx) -> Option<ChatMessage> {
    let start;
    let row = {
        let mut all = lock();
        let chat = crate::chatstore::get(chat_id).filter(|c| !c.crew_ids.is_empty())?;
        let row = chat.messages.into_iter().find(|m| m.id == row_id && m.role == "user")?;
        start = enqueue(&mut all, chat_id, &row, ctx);
        row
    };
    if start {
        tokio::spawn(pump(chat_id.to_string()));
    }
    Some(row)
}

/// Queue the job; true when the caller must start the pump.
fn enqueue(all: &mut HashMap<String, State>, chat_id: &str, row: &ChatMessage, ctx: SendCtx) -> bool {
    let st = all.entry(chat_id.to_string()).or_default();
    st.ctx = Some(ctx);
    st.push_user(Job {
        row_id: row.id.clone(),
        text: crate::chatstore::content_to_text(&row.content),
        depth: 0,
        target: None,
        from: String::new(),
    });
    !std::mem::replace(&mut st.running, true)
}

/// True when the chat ends on a user message nobody answered or said anything about.
pub fn is_unanswered(messages: &[ChatMessage]) -> bool {
    messages.last().is_some_and(|m| m.role == "user")
}

/// Stop was pressed in this chat.
pub fn note_stop(chat_id: &str) {
    if let Some(st) = lock().get_mut(chat_id) {
        st.stops += 1;
    }
}

/// Forget the messages still waiting for an answer. Counts as a stop, so a reply that ends right
/// now hands nothing over either.
pub fn drop_waiting(chat_id: &str) {
    if let Some(st) = lock().get_mut(chat_id) {
        st.stops += 1;
        st.queue.clear();
    }
}

fn stop_count(chat_id: &str) -> u64 {
    lock().get(chat_id).map_or(0, |s| s.stops)
}

/// A deleted chat leaves nothing behind.
pub fn forget(chat_id: &str) {
    lock().remove(chat_id);
}

/// After a restart the queue is gone: a group chat ending on a message nobody answered would hang
/// silently, so say so once, at startup.
pub fn note_unanswered_all() {
    for summary in crate::chatstore::list_all() {
        let Some(id) = summary.get("id").and_then(|v| v.as_str()) else { continue };
        if summary.get("crew_ids").and_then(|v| v.as_array()).is_none_or(|a| a.is_empty()) {
            continue;
        }
        note_if_unanswered(&mut lock(), id);
    }
}

/// The startup notice for one chat. Under the queue lock, so a message sent while the app starts
/// (queued, so the chat is busy) is never marked as unanswered.
fn note_if_unanswered(all: &mut HashMap<String, State>, chat_id: &str) -> bool {
    let busy = all.get(chat_id).is_some_and(|s| s.running || !s.queue.is_empty());
    if busy || !crate::chatstore::get(chat_id).is_some_and(|c| is_unanswered(&c.messages)) {
        return false;
    }
    crate::chatstore::append_message(chat_id, "system", json!("This message didn't get an answer. Send it again."));
    true
}

async fn pump(chat_id: String) {
    let mut guard = PumpGuard(Some(chat_id.clone()));
    loop {
        let next = {
            let mut all = lock();
            let st = all.entry(chat_id.clone()).or_default();
            match st.queue.pop_front() {
                Some(job) => Some((job, st.ctx.clone().unwrap_or_default())),
                None => {
                    st.running = false;
                    None
                }
            }
        };
        let Some((job, ctx)) = next else {
            guard.0 = None;
            return;
        };
        run_job(&chat_id, job, ctx).await;
    }
}

fn say(chat_id: &str, text: String) {
    // One notice in a row is enough.
    let same_last = crate::chatstore::get(chat_id)
        .and_then(|c| c.messages.last().map(|m| m.role == "system" && crate::chatstore::content_to_text(&m.content) == text))
        .unwrap_or(false);
    if !same_last {
        crate::chatstore::append_message(chat_id, "system", json!(text));
    }
}

async fn run_job(chat_id: &str, job: Job, ctx: SendCtx) {
    use futures_util::StreamExt;
    let Some(chat) = crate::chatstore::get(chat_id) else { return };
    let members: Vec<CrewMember> = chat.crew_ids.iter().filter_map(|id| crate::crewstore::get(id)).collect();
    let speaker = match plan_job(&chat.messages, &members, &job, now_ms(), replies_per_hour()) {
        Plan::NoMembers => {
            lock().entry(chat_id.to_string()).or_default().queue.clear();
            say(chat_id, "Everyone in this group chat has been removed from your crew. Start a new group chat from the Crew page.".into());
            return;
        }
        Plan::Capped(min) => {
            // Messages typed meanwhile stay unanswered; one notice is enough.
            lock().entry(chat_id.to_string()).or_default().queue.clear();
            say(chat_id, cap_message(min));
            return;
        }
        Plan::Skip => return,
        Plan::Speak(i) => members[i].clone(),
    };
    // Settings → Usage: the monthly limit stops group replies too, with the same one notice.
    if let crate::spend::Gate::Stop(text) = crate::spend::check(&ctx.model_id) {
        lock().entry(chat_id.to_string()).or_default().queue.clear();
        say(chat_id, text);
        return;
    }
    let _mark = ReplyingMark::new(chat_id, &speaker.id);
    let stops_before = stop_count(chat_id);
    let prompt = if job.depth == 0 {
        job.text.clone()
    } else {
        format!(
            "{from} mentioned you in the group chat: \"{}\"\n\nAnswer them, in the group. To ask {from} something back, put @{from} in your message.",
            job.text,
            from = job.from
        )
    };
    let turn = GroupTurn { speaker: speaker.id.clone(), history_before: (job.depth == 0).then(|| job.row_id.clone()) };
    let stream = crate::agent::run_agent_turn(
        chat_id.to_string(),
        String::new(),
        ctx.model_id,
        prompt,
        Vec::new(),
        ctx.project_id,
        ctx.plan_mode,
        ctx.auto_approve,
        ctx.artifact_mode,
        ctx.web_search,
        Some(style_note(&speaker, &members)),
        None,
        ctx.effort,
        Some(turn),
    );
    futures_util::pin_mut!(stream);
    while stream.next().await.is_some() {}
    drop(_mark);

    // A stopped reply hands nothing over, even if its partial text names someone.
    if stop_count(chat_id) != stops_before {
        return;
    }
    // A reply that @mentions another member hands the turn to them.
    let Some(after) = crate::chatstore::get(chat_id) else { return };
    let Some(row) = after.messages.iter().rev().find(|m| m.role == "assistant" && m.speaker == speaker.id) else { return };
    let raw = crate::chatstore::content_to_text(&row.content);
    let reply = strip_own_name(&speaker.name, &raw);
    if reply != raw && row.content.is_string() {
        crate::chatstore::update_message(chat_id, &row.id, Some(json!(reply)), None);
    }
    // Use the members as they are now: someone may have joined or left during the reply.
    let members = members_of(chat_id);
    if let Some(i) = next_handoff(&members, &speaker.id, &reply, job.depth, &job.from) {
        let mut all = lock();
        all.entry(chat_id.to_string()).or_default().push_handoff(Job {
            row_id: job.row_id,
            text: reply,
            depth: job.depth + 1,
            target: Some(members[i].id.clone()),
            from: speaker.name.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, name: &str, job: &str, apps: &[&str]) -> CrewMember {
        CrewMember {
            id: id.into(),
            name: name.into(),
            instructions: job.into(),
            apps: apps.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        }
    }

    fn crew() -> Vec<CrewMember> {
        vec![
            member("a", "Penny Lane", "Keeps the books and tracks invoices.", &[]),
            member("b", "Max", "Reads and answers email.", &["gmail"]),
            member("c", "Maxine", "Plans trips.", &[]),
        ]
    }

    fn reply(at: u64, speaker: &str) -> ChatMessage {
        ChatMessage {
            id: format!("r{at}"),
            role: "assistant".into(),
            content: serde_json::json!("hi"),
            created_at: at,
            activities: vec![],
            tool_trace: vec![],
            usage: None, spend: None,
            speaker: speaker.into(),
        }
    }

    #[test]
    fn one_message_has_one_speaker() {
        let crew = crew();
        // A name picks that member, by first name or full name, only as a whole word.
        assert_eq!(pick_speaker(&crew, "hey @max can you look", None), Some(1));
        assert_eq!(pick_speaker(&crew, "@Maxine and @Penny, hello", None), Some(2));
        assert_eq!(pick_speaker(&crew, "@penny lane thanks", None), Some(0));
        // Naming two or everyone still picks one: the first named.
        assert_eq!(pick_speaker(&crew, "@everyone ping", None), Some(0));
        // No name: the best match on the job, else the first member.
        assert_eq!(pick_speaker(&crew, "any new email from the bank?", None), Some(1));
        assert_eq!(pick_speaker(&crew, "good morning", None), Some(0));
        assert_eq!(pick_speaker(&[], "hello", None), None);
        // Mentioning someone who isn't in the chat does not pick anyone else's name.
        assert_eq!(pick_speaker(&crew, "@zed are you there", None), Some(0));
    }

    #[test]
    fn replies_stop_at_the_hourly_cap_and_come_back() {
        let now = 10 * HOUR_MS;
        let few: Vec<_> = (0..4).map(|i| reply(now - i * 60_000, "a")).collect();
        assert_eq!(minutes_until_next_reply(&few, now, 5), None);
        // The cap counts replies from members, not the user's messages or old ones.
        let mut full: Vec<_> = (0..5).map(|i| reply(now - 10 * 60_000 - i * 60_000, "a")).collect();
        full.push(reply(now - 2 * HOUR_MS, "a"));
        full.push(ChatMessage { role: "user".into(), speaker: String::new(), ..reply(now, "") });
        // Five in the last hour: the oldest (14 min ago) leaves in 46 minutes.
        assert_eq!(minutes_until_next_reply(&full, now, 5), Some(46));
        assert_eq!(minutes_until_next_reply(&full, now, 6), None);
        assert!(cap_message(1).ends_with("1 minute."));
        assert!(cap_message(46).ends_with("46 minutes."));
    }

    #[test]
    fn the_note_names_only_the_speaker_and_the_others() {
        let crew = crew();
        let note = style_note(&crew[1], &crew);
        assert!(note.contains("You are Max") && note.contains("Penny Lane, Maxine") && !note.contains("Max,"));
    }

    fn job(row: &str, text: &str, depth: u8) -> Job {
        Job { row_id: row.into(), text: text.into(), depth, target: None, from: String::new() }
    }

    #[test]
    fn messages_wait_in_order_and_a_hand_off_goes_next() {
        let mut st = State::default();
        st.push_user(job("u1", "first", 0));
        st.push_user(job("u2", "second", 0));
        st.push_user(job("u3", "third", 0));
        // u1 is answered first. Its reply hands over, and that answer comes before u2 and u3, which were typed meanwhile.
        assert_eq!(st.queue.pop_front().unwrap().row_id, "u1");
        st.push_handoff(job("u1", "over to you", 1));
        let order: Vec<_> = st.queue.iter().map(|j| (j.row_id.as_str(), j.depth)).collect();
        assert_eq!(order, vec![("u1", 1), ("u2", 0), ("u3", 0)]);
    }

    #[test]
    fn a_job_is_routed_at_its_turn_and_a_hand_off_names_its_speaker() {
        let crew = crew();
        let now = 10 * HOUR_MS;
        let mut j = job("u1", "@maxine hello", 0);
        assert_eq!(plan_job(&[], &crew, &j, now, 20), Plan::Speak(2));
        // A hand-off's target wins over what the text says.
        j.target = Some("a".into());
        assert_eq!(plan_job(&[], &crew, &j, now, 20), Plan::Speak(0));
        // A target who has left means nobody else steps in.
        j.target = Some("gone".into());
        assert_eq!(plan_job(&[], &crew, &j, now, 20), Plan::Skip);
        assert_eq!(plan_job(&[], &[], &j, now, 20), Plan::NoMembers);
    }

    #[test]
    fn hand_offs_stop_at_the_limit_and_never_go_back_to_the_speaker() {
        let crew = crew();
        // Max mentions Penny: Penny is next. Mentioning yourself, or nobody, hands off to nobody.
        assert_eq!(next_handoff(&crew, "b", "ok, @penny can you check?", 0, ""), Some(0));
        assert_eq!(next_handoff(&crew, "b", "i'll do it, says @max", 0, ""), None);
        assert_eq!(next_handoff(&crew, "b", "all done", 0, ""), None);
        // The last allowed reply in a chain hands off to no one.
        assert_eq!(next_handoff(&crew, "b", "@penny again", 1, ""), Some(0));
        assert_eq!(next_handoff(&crew, "b", "@penny again", MAX_HANDOFFS, ""), None);
        // Asked by someone, a question back without an @ goes back to them; a plain answer ends it.
        assert_eq!(next_handoff(&crew, "b", "you think it holds?", 1, "Penny Lane"), Some(0));
        assert_eq!(next_handoff(&crew, "b", "you think it holds?", 0, "Penny Lane"), None);
        assert_eq!(next_handoff(&crew, "b", "it holds.", 1, "Penny Lane"), None);
    }

    #[test]
    fn no_name_keeps_talking_to_the_last_speaker_and_a_plain_name_is_not_a_pick() {
        let crew = crew();
        // "ping max" talks about Max: the one you were talking to (Maxine) answers.
        assert_eq!(pick_speaker(&crew, "can you ping max about it", Some("c")), Some(2));
        assert_eq!(pick_speaker(&crew, "good morning", None), Some(0));
        // A job match still wins over the last speaker.
        assert_eq!(pick_speaker(&crew, "any new email from the bank?", Some("c")), Some(1));
    }

    #[test]
    fn a_copied_name_label_is_taken_off() {
        assert_eq!(strip_own_name("Ghostty", "Ghostty: fair, the swap is easy."), "fair, the swap is easy.");
        assert_eq!(strip_own_name("Ghostty", "ghostty:  hi"), "hi");
        assert_eq!(strip_own_name("Ghostty", "Ghostty is here"), "Ghostty is here");
        assert_eq!(strip_own_name("Ghostty", "hi"), "hi");
    }

    #[test]
    fn the_cap_holds_across_hand_offs() {
        let crew = crew();
        let now = 10 * HOUR_MS;
        // Two replies already in the last hour and a cap of 3: the next hand-off still speaks...
        let mut rows = vec![reply(now - 60_000, "a"), reply(now - 30_000, "b")];
        let handoff = Job { target: Some("c".into()), ..job("u1", "hi", 1) };
        assert_eq!(plan_job(&rows, &crew, &handoff, now, 3), Plan::Speak(2));
        // ...and once that one is in, the next hand-off is held back by the same cap.
        rows.push(reply(now, "c"));
        assert!(matches!(plan_job(&rows, &crew, &handoff, now, 3), Plan::Capped(_)));
    }

    #[test]
    fn members_can_be_added_and_removed_within_one_to_four() {
        let ids: Vec<String> = vec!["a".into(), "b".into()];
        assert_eq!(added(&ids, "c").unwrap(), vec!["a", "b", "c"]);
        assert!(added(&ids, "a").unwrap_err().contains("already"));
        let full: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        assert!(added(&full, "e").unwrap_err().contains("up to 4"));
        assert_eq!(removed(&ids, "a", false).unwrap(), vec!["b"]);
        assert!(removed(&ids, "z", false).is_err());
        let one: Vec<String> = vec!["a".into()];
        assert!(removed(&one, "a", false).unwrap_err().contains("at least one member"));
        assert_eq!(removed(&one, "a", true).unwrap(), Vec::<String>::new(), "a group shared with people can drop its last crew member");
    }

    #[test]
    fn a_chat_ending_on_a_user_message_is_unanswered() {
        let user = ChatMessage { role: "user".into(), speaker: String::new(), ..reply(1, "") };
        let system = ChatMessage { role: "system".into(), speaker: String::new(), ..reply(2, "") };
        assert!(is_unanswered(&[reply(0, "a"), user.clone()]));
        // An answer, or any note after it (a cap notice, "Sam joined"), means it was dealt with.
        assert!(!is_unanswered(&[user.clone(), reply(3, "a")]));
        assert!(!is_unanswered(&[user, system]));
        assert!(!is_unanswered(&[]));
    }

    /// Env-mutating test: holds the home lock and cleans up after itself.
    #[test]
    fn startup_note_skips_busy_chats_and_answer_needs_a_group() {
        let _env_guard = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var("ZWORK_HOME").ok();
        let home = std::env::temp_dir().join(format!("zwork-crewgroup-{}", uuid::Uuid::new_v4().simple()));
        std::env::set_var("ZWORK_HOME", &home);

        let chat = crate::chatstore::create("g", "m", "");
        crate::chatstore::set_members(&chat.id, vec!["a".into()]);
        crate::chatstore::append_message(&chat.id, "user", json!("hi"));
        let mut all: HashMap<String, State> = HashMap::new();
        // A message sent while the app starts is queued: no "didn't get an answer" under it.
        all.entry(chat.id.clone()).or_default().running = true;
        assert!(!note_if_unanswered(&mut all, &chat.id));
        assert_eq!(crate::chatstore::get(&chat.id).unwrap().messages.len(), 1);
        // Nothing queued after a restart: the note goes in once.
        all.clear();
        assert!(note_if_unanswered(&mut all, &chat.id));
        assert!(!note_if_unanswered(&mut all, &chat.id));

        // Regenerate only answers in a group chat.
        let plain = crate::chatstore::create("p", "m", "");
        let row = crate::chatstore::append_message(&plain.id, "user", json!("hi")).unwrap();
        assert!(answer(&plain.id, &row.id, SendCtx::default()).is_none());
        assert!(lock().get(&plain.id).is_none());

        std::env::remove_var("ZWORK_HOME");
        if let Some(p) = prev {
            std::env::set_var("ZWORK_HOME", p);
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn stop_is_counted_without_creating_state_and_forget_clears_it() {
        note_stop("never-seen");
        assert!(lock().get("never-seen").is_none());
        assert_eq!(replying("never-seen"), Vec::<String>::new());
        assert!(!busy("never-seen"));
        assert!(lock().get("never-seen").is_none());
        lock().entry("c-stop".into()).or_default();
        assert_eq!(stop_count("c-stop"), 0);
        note_stop("c-stop");
        assert_eq!(stop_count("c-stop"), 1);
        // Stopping the whole group also drops the messages still waiting.
        lock().entry("c-stop".into()).or_default().push_user(job("u2", "second", 0));
        assert!(busy("c-stop"));
        drop_waiting("c-stop");
        assert!(!busy("c-stop"));
        assert_eq!(stop_count("c-stop"), 2);
        forget("c-stop");
        assert!(lock().get("c-stop").is_none());
    }

    #[test]
    fn a_pump_that_ends_normally_leaves_a_newer_pumps_flags_alone() {
        lock().entry("c-guard".into()).or_default().running = true;
        // Normal end: disarmed, so a newer pump's `running` stays.
        let mut g = PumpGuard(Some("c-guard".into()));
        g.0 = None;
        drop(g);
        assert!(lock().get("c-guard").unwrap().running);
        // Dying mid-chain: armed, so the chat is not left stuck.
        drop(PumpGuard(Some("c-guard".into())));
        assert!(!lock().get("c-guard").unwrap().running);
        forget("c-guard");
    }
}
