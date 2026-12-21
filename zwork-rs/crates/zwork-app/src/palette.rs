//! Ctrl/Cmd+K quick search: a few actions plus the chat list, filtered by what
//! the user types. UI-free so the filter is unit-tested.

use crate::model::ChatSummaryUi;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewChat,
    Settings,
    Today,
    Inbox,
    Notes,
    Scheduled,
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
}

/// (action, label, words that also find it)
const ACTIONS: [(Action, &str, &str); 7] = [
    (Action::NewChat, "New chat", "start fresh"),
    (Action::Settings, "Open settings", "preferences models api keys"),
    (Action::Today, "Today", "home"),
    (Action::Inbox, "Inbox", "mail email"),
    (Action::Notes, "Notes", ""),
    (Action::Scheduled, "Scheduled tasks", "recurring automations"),
    (Action::Projects, "Projects", "folders"),
];

const MAX_CHATS: usize = 60;

/// Actions first, then chats (newest first, as given). An empty query lists all.
pub fn results(chats: &[ChatSummaryUi], query: &str) -> Vec<Entry> {
    let q = query.trim().to_lowercase();
    let has = |s: &str| s.to_lowercase().contains(&q);
    let actions = ACTIONS
        .iter()
        .filter(|(_, label, words)| q.is_empty() || has(label) || has(words))
        .map(|(a, label, _)| Entry { target: Target::Action(*a), label: (*label).into(), detail: String::new() });
    let found = chats
        .iter()
        .filter(|c| q.is_empty() || has(&c.title) || has(&c.preview))
        .take(MAX_CHATS)
        .map(|c| Entry { target: Target::Chat(c.id.clone()), label: c.title.clone(), detail: c.preview.clone() });
    actions.chain(found).collect()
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
        assert_eq!(r[0].target, Target::Action(Action::Settings));
        assert!(results(&[], "zzz").is_empty());
    }

    #[test]
    fn caps_chat_results() {
        let chats: Vec<_> = (0..100).map(|i| chat(&i.to_string(), "same", "")).collect();
        assert_eq!(results(&chats, "same").len(), MAX_CHATS);
    }
}
