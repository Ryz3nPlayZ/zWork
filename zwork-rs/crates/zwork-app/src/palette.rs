//! Ctrl/Cmd+K quick search: a few actions plus the chat list, filtered by what
//! the user types. UI-free so the filter is unit-tested.

use crate::model::ChatSummaryUi;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewChat,
    Settings,
    Models,
    Memory,
    Usage,
    Connectors,
    Skills,
    Plan,
    Projects,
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
    /// Chat preview line; empty for actions.
    pub detail: String,
    /// A chat's last change, for "Today" / "This week" / "Earlier"; 0 for actions.
    pub updated_at: i64,
}

/// (action, label, words that also find it): React's SearchModal list, in its order.
const ACTIONS: [(Action, &str, &str); 9] = [
    (Action::NewChat, "New Chat", "new chat start fresh"),
    (Action::Settings, "Open Settings", "settings preferences config"),
    (Action::Models, "Manage Models & API Keys", "models api keys provider anthropic openai"),
    (Action::Memory, "See what zWork remembers", "memory memories remember forget personalization"),
    (Action::Usage, "View usage", "analytics usage stats"),
    (Action::Connectors, "Connectors & Integrations", "connectors integrations mcp composio"),
    (Action::Skills, "Skills", "skills store add teach skills.sh"),
    (Action::Plan, "Upgrade Plan", "plan upgrade billing"),
    (Action::Projects, "Projects", "projects folders"),
];

const MAX_CHATS: usize = 60;

/// Actions first, then chats (newest first, as given). An empty query lists all.
pub fn results(chats: &[ChatSummaryUi], query: &str) -> Vec<Entry> {
    let q = query.trim().to_lowercase();
    let has = |s: &str| s.to_lowercase().contains(&q);
    let actions = ACTIONS
        .iter()
        .filter(|(_, label, words)| q.is_empty() || has(label) || words.contains(&q))
        .map(|(a, label, _)| Entry { target: Target::Action(*a), label: (*label).into(), detail: String::new(), updated_at: 0 });
    let found = chats
        .iter()
        .filter(|c| q.is_empty() || has(&c.title) || has(&c.preview))
        .take(MAX_CHATS)
        .map(|c| Entry { target: Target::Chat(c.id.clone()), label: c.title.clone(), detail: c.preview.clone(), updated_at: c.updated_at });
    actions.chain(found).collect()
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

/// Where the first case-blind match of `q` sits in `text`, as byte offsets, for highlighting.
pub fn find_match(text: &str, q: &str) -> Option<(usize, usize)> {
    let q = q.trim();
    if q.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; only highlight when it doesn't.
    if lower.len() != text.len() {
        return None;
    }
    let ql = q.to_lowercase();
    let start = lower.find(&ql)?;
    Some((start, start + ql.len())).filter(|(s, e)| text.is_char_boundary(*s) && text.is_char_boundary(*e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: &str, title: &str, preview: &str) -> ChatSummaryUi {
        ChatSummaryUi { id: id.into(), title: title.into(), preview: preview.into(), ..Default::default() }
    }

    #[test]
    fn empty_query_lists_everything() {
        let r = results(&[chat("1", "Taxes", ""), chat("2", "Lunch", "")], "  ");
        assert_eq!(r.len(), ACTIONS.len() + 2);
        assert_eq!(r[0].target, Target::Action(Action::NewChat));
    }

    #[test]
    fn matches_title_or_preview_ignoring_case() {
        let chats = [chat("1", "Taxes 2026", ""), chat("2", "Lunch", "ask about INVOICE"), chat("3", "Other", "")];
        let ids: Vec<_> = results(&chats, "invoice")
            .into_iter()
            .filter_map(|e| if let Target::Chat(id) = e.target { Some(id) } else { None })
            .collect();
        assert_eq!(ids, ["2"]);
        assert!(results(&chats, "TAX").iter().any(|e| e.target == Target::Chat("1".into())));
    }

    #[test]
    fn actions_match_label_or_keywords() {
        let r = results(&[], "api keys");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].target, Target::Action(Action::Models));
        assert!(results(&[], "zzz").is_empty());
    }

    #[test]
    fn says_when_and_where_it_matched() {
        use chrono::TimeZone;
        let now = chrono::Local.with_ymd_and_hms(2026, 12, 25, 12, 0, 0).unwrap();
        assert_eq!(bucket(now.timestamp_millis() - 3_600_000, now), "Today");
        assert_eq!(bucket(now.timestamp_millis() - 3 * 86_400_000, now), "This week");
        assert_eq!(bucket(now.timestamp_millis() - 30 * 86_400_000, now), "Earlier");
        assert_eq!(find_match("Venue quotes", "QUO"), Some((6, 9)));
        assert_eq!(find_match("Venue", ""), None);
    }

    #[test]
    fn caps_chat_results() {
        let chats: Vec<_> = (0..100).map(|i| chat(&i.to_string(), "same", "")).collect();
        assert_eq!(results(&chats, "same").len(), MAX_CHATS);
    }
}
