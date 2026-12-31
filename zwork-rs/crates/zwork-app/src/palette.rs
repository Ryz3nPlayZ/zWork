//! Ctrl/Cmd+K quick search: the chats, by name or by what was said in them, and
//! every place in the app. UI-free so the filter is unit-tested.

use std::ops::Range;

use crate::model::ChatSummaryUi;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewChat,
    Home,
    Motes,
    Inbox,
    Notes,
    Meetings,
    Scheduled,
    Crew,
    Finance,
    Projects,
    Settings,
    Models,
    Memory,
    Connectors,
    Skills,
    Usage,
    Keys,
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Action(Action),
    Chat(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub target: Target,
    pub label: String,
    /// A line from the chat; empty for places.
    pub detail: String,
    /// A chat's last change, for "Today" / "This week" / "Earlier"; 0 for places.
    pub updated_at: i64,
}

/// (place, its name in the sidebar or in Settings, other words people type for it).
const PLACES: [(Action, &str, &str); 18] = [
    (Action::NewChat, "New chat", "start fresh"),
    (Action::Home, "Home", "today calendar week"),
    (Action::Motes, "Motes", "voice companion"),
    (Action::Inbox, "Inbox", "results approve"),
    (Action::Notes, "Notes", "write"),
    (Action::Meetings, "Meetings", "record transcript call"),
    (Action::Scheduled, "Scheduled", "tasks jobs automation repeat"),
    (Action::Crew, "Crew", "members helpers group"),
    (Action::Finance, "Finance", "money stocks portfolio"),
    (Action::Projects, "Projects", "folders files"),
    (Action::Settings, "Settings", "preferences options"),
    (Action::Models, "Models", "ai provider api keys"),
    (Action::Memory, "Memory", "remember forget memories"),
    (Action::Connectors, "Connected apps", "connectors integrations gmail calendar slack"),
    (Action::Skills, "Skills", "teach store"),
    (Action::Usage, "Usage & plan", "limit cost spending upgrade pro max pay billing price"),
    (Action::Keys, "Keyboard shortcuts", "keys"),
    (Action::Help, "Help & about", "report problem guides version update support"),
];

const RECENT: usize = 6;
const MAX_CHATS: usize = 40;

pub fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

fn has_all(text: &str, words: &[String]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|w| text.contains(w.as_str()))
}

/// `chats` newest first; `said`: (chat id, a piece of the message) from the engine for this
/// query; `open`: the chat on screen, which the list of recent ones leaves out.
/// Nothing typed: recent chats, then every place. Else chats by name, by their last
/// message and by what was said earlier, then places; a place whose name is being typed
/// comes first.
pub fn results(chats: &[ChatSummaryUi], said: &[(String, String)], open: Option<&str>, finance: bool, query: &str) -> Vec<Entry> {
    let q = words(query);
    let last = |c: &ChatSummaryUi| if c.last_preview.is_empty() { c.preview.clone() } else { c.last_preview.clone() };
    let chat = |c: &ChatSummaryUi, detail: &str| Entry { target: Target::Chat(c.id.clone()), label: c.title.clone(), detail: around(&plain(detail), &q), updated_at: c.updated_at };
    let there: Vec<Entry> = PLACES
        .iter()
        .filter(|(a, name, other)| (finance || *a != Action::Finance) && has_all(&format!("{name} {other}"), &q))
        .map(|(a, name, _)| Entry { target: Target::Action(*a), label: (*name).into(), detail: String::new(), updated_at: 0 })
        .collect();
    if q.is_empty() {
        let recent = chats.iter().filter(|c| Some(c.id.as_str()) != open).take(RECENT).map(|c| chat(c, &last(c)));
        return recent.chain(there).collect();
    }

    let named = |c: &&ChatSummaryUi| has_all(&c.title, &q);
    let lately = |c: &&ChatSummaryUi| !named(c) && has_all(&format!("{} {} {}", c.title, c.last_preview, c.preview), &q);
    let mut found: Vec<Entry> = chats.iter().filter(named).chain(chats.iter().filter(lately)).map(|c| chat(c, &last(c))).collect();
    for (id, line) in said {
        let target = Target::Chat(id.clone());
        if let Some(c) = chats.iter().find(|c| c.id == *id).filter(|_| !found.iter().any(|e| e.target == target)) {
            found.push(chat(c, line));
        }
    }
    found.truncate(MAX_CHATS);
    if there.iter().any(|e| e.label.to_lowercase().starts_with(&q[0])) {
        there.into_iter().chain(found).collect()
    } else {
        found.into_iter().chain(there).collect()
    }
}

/// "Today", "This week" or "Earlier", as React's `bucketFor`. Takes seconds or milliseconds.
pub fn bucket(ts: i64, now: chrono::DateTime<chrono::Local>) -> &'static str {
    let ms = if ts < 1_000_000_000_000 { ts * 1000 } else { ts };
    match chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local)) {
        Some(d) if d.date_naive() == now.date_naive() => "Today",
        Some(_) if ms > now.timestamp_millis() - 7 * 86_400_000 => "This week",
        _ => "Earlier",
    }
}

/// A piece of a message without its bold, code, table and heading marks.
fn plain(text: &str) -> String {
    let text = text.replace("**", "").replace(['`', '|'], " ");
    text.split_whitespace().filter(|w| !w.chars().all(|c| matches!(c, '#' | '-' | ':'))).collect::<Vec<_>>().join(" ")
}

/// `text` from just before the first match, so a match late in a message is in sight.
fn around(text: &str, words: &[String]) -> String {
    let at = matches(text, words).first().map_or(0, |r| text[..r.start].chars().count());
    if at <= 40 {
        return text.to_string();
    }
    let rest: String = text.chars().skip(at - 30).collect();
    format!("\u{2026}{}", rest.split_once(' ').map_or(rest.as_str(), |(_, r)| r))
}

/// Where the words sit in `text`, as byte ranges in order, for highlighting.
pub fn matches(text: &str, words: &[String]) -> Vec<Range<usize>> {
    let lower = text.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; only highlight when it doesn't.
    if lower.len() != text.len() {
        return Vec::new();
    }
    let mut found: Vec<Range<usize>> = words.iter().flat_map(|w| lower.match_indices(w.as_str()).map(|(i, m)| i..i + m.len())).collect();
    found.retain(|r| text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
    found.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    let mut end = 0;
    found.retain(|r| {
        let free = r.start >= end;
        end = if free { r.end } else { end };
        free
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: &str, title: &str, preview: &str) -> ChatSummaryUi {
        ChatSummaryUi { id: id.into(), title: title.into(), preview: preview.into(), ..Default::default() }
    }

    fn ids(r: &[Entry]) -> Vec<String> {
        r.iter()
            .map(|e| match &e.target {
                Target::Chat(id) => id.clone(),
                Target::Action(a) => format!("{a:?}"),
            })
            .collect()
    }

    #[test]
    fn nothing_typed_lists_recent_chats_then_places() {
        let chats: Vec<_> = (0..10).map(|i| chat(&i.to_string(), "Same", "")).collect();
        let r = ids(&results(&chats, &[], Some("1"), false, "  "));
        assert_eq!(r[..RECENT], ["0", "2", "3", "4", "5", "6"]);
        assert_eq!(r[RECENT], "NewChat");
        assert!(!r.contains(&"Finance".to_string()));
        assert_eq!(r.len(), RECENT + PLACES.len() - 1);
    }

    #[test]
    fn finds_words_in_any_order_by_name_last_message_and_earlier_ones() {
        let chats = [chat("last", "Lunch", "ask Sam about the BIRTHDAY"), chat("name", "Birthday ideas for Sam", ""), chat("said", "Offsite", ""), chat("no", "Other", "")];
        let said = [("name".to_string(), String::new()), ("said".to_string(), "| **Sam** | has a birthday |".to_string()), ("gone".to_string(), String::new())];
        let r = results(&chats, &said, None, false, "sam birthday");
        assert_eq!(ids(&r), ["name", "last", "said"]);
        assert_eq!(r[2].detail, "Sam has a birthday");
        assert!(results(&chats, &[], None, false, "zebra").is_empty());
    }

    #[test]
    fn a_place_being_typed_comes_before_chats_that_have_the_word() {
        let chats = [chat("1", "Settings for the printer", ""), chat("2", "Billing question", "")];
        assert_eq!(ids(&results(&chats, &[], None, false, "sett")), ["Settings", "1"]);
        assert_eq!(ids(&results(&chats, &[], None, false, "billing")), ["2", "Usage"]);
        assert_eq!(ids(&results(&[], &[], None, true, "money")), ["Finance"]);
    }

    #[test]
    fn a_late_match_stays_in_sight() {
        let long = format!("{}and Harbour Hall was the cheapest", "We went through every supplier. ".repeat(4));
        let line = around(&long, &words("harbour"));
        assert!(line.starts_with('\u{2026}') && line.contains("Harbour Hall was") && line.len() < 80, "{line}");
        assert_eq!(around("Harbour Hall", &words("hall")), "Harbour Hall");
    }

    #[test]
    fn marks_every_word_once() {
        assert_eq!(matches("Venue quotes, venue", &words("QUO ven venue")), [0..5, 6..9, 14..19]);
        assert!(matches("Venue", &[]).is_empty());
    }

    #[test]
    fn says_when() {
        use chrono::TimeZone;
        let now = chrono::Local.with_ymd_and_hms(2026, 12, 25, 12, 0, 0).unwrap();
        assert_eq!(bucket(now.timestamp_millis() - 3_600_000, now), "Today");
        assert_eq!(bucket(now.timestamp_millis() - 3 * 86_400_000, now), "This week");
        assert_eq!(bucket(now.timestamp_millis() - 30 * 86_400_000, now), "Earlier");
    }
}
