//! Crew group chat: a chat with 1 to 4 crew members where each message from
//! the user is answered by exactly one of them. The choice and the limits live
//! here, in code, not in a prompt: a message never wakes everyone.

use crate::chatstore::ChatMessage;
use crate::crewstore::CrewMember;

pub const MAX_MEMBERS: usize = 4;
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
/// and apps share the most words with it, else the first. Always exactly one.
pub fn pick_speaker(members: &[CrewMember], message: &str) -> Option<usize> {
    if members.is_empty() {
        return None;
    }
    if let Some(i) = mentioned(members, message) {
        return Some(i);
    }
    let asked = words(message);
    let score = |m: &CrewMember| {
        let job = words(&format!("{} {} {}", m.name, m.instructions, m.apps.join(" ")));
        asked.iter().filter(|w| job.contains(w)).count()
    };
    let mut best = 0;
    for (i, m) in members.iter().enumerate().skip(1) {
        if score(m) > score(&members[best]) {
            best = i;
        }
    }
    Some(best)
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
        "## Group chat\nYou are {} in a group chat with the user.{with} Only you answer this message; never speak for anyone else. \
Text like a person: one or two short messages, usually under 15 words each, lowercase is fine, no markdown, lists or headers. \
Do not start your message with your name. If you need to do real work first, do it, then say the result in a line or two. \
Earlier messages from other members are labelled with their name.",
        speaker.name
    )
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
        assert_eq!(pick_speaker(&crew, "hey @max can you look"), Some(1));
        assert_eq!(pick_speaker(&crew, "@Maxine and @Penny, hello"), Some(2));
        assert_eq!(pick_speaker(&crew, "@penny lane thanks"), Some(0));
        // Naming two or everyone still picks one: the first named.
        assert_eq!(pick_speaker(&crew, "@everyone ping"), Some(0));
        // No name: the best match on the job, else the first member.
        assert_eq!(pick_speaker(&crew, "any new email from the bank?"), Some(1));
        assert_eq!(pick_speaker(&crew, "good morning"), Some(0));
        assert_eq!(pick_speaker(&[], "hello"), None);
        // Mentioning someone who isn't in the chat does not pick anyone else's name.
        assert_eq!(pick_speaker(&crew, "@zed are you there"), Some(0));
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
}
