//! Slash-command model for the composer (`/` menu): built-in prompt templates
//! (same defaults as the original app), client-known built-ins like
//! `/sort-my-chats`, and the sidecar's `/api/commands` (prompt files + skills).
//!
//! Kept UI-free so trigger parsing, filtering and insertion are unit-tested.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashKind {
    /// Local prompt template: selecting inserts the full prompt body.
    Template,
    /// Built-in command understood by the sidecar or the app: inserts `/name `.
    Builtin,
    Command,
    Skill,
}

impl SlashKind {
    pub fn label(self) -> &'static str {
        match self {
            SlashKind::Template => "template",
            SlashKind::Builtin => "built-in",
            SlashKind::Command => "command",
            SlashKind::Skill => "skill",
        }
    }

    pub fn is_command(self) -> bool {
        matches!(self, SlashKind::Builtin | SlashKind::Command | SlashKind::Skill)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlashItem {
    pub trigger: String,
    pub title: String,
    pub description: String,
    pub kind: SlashKind,
    /// For templates, the prompt body inserted on selection. For commands the
    /// trigger is inserted instead.
    pub body: String,
}

impl SlashItem {
    pub fn insert_text(&self) -> String {
        match self.kind {
            SlashKind::Template => self.body.clone(),
            _ => format!("/{} ", self.trigger),
        }
    }
}

/// Built-in prompt templates, mirroring the original `DEFAULT_TEMPLATES`.
pub fn default_templates() -> Vec<SlashItem> {
    let tpl = |trigger: &str, title: &str, body: &str| SlashItem {
        trigger: trigger.to_string(),
        title: title.to_string(),
        description: body.split_whitespace().collect::<Vec<_>>().join(" "),
        kind: SlashKind::Template,
        body: body.to_string(),
    };
    vec![
        tpl(
            "summarize",
            "Summarize",
            "Summarize the following clearly and concisely. Lead with a one-sentence takeaway, then 3-5 bullet points covering the most important details.\n\n",
        ),
        tpl(
            "reply",
            "Reply to a message",
            "Write a reply to the message below. Keep it friendly, clear, and short. Answer every question it asks. Give me the reply only, ready to paste.\n\nMessage:\n",
        ),
        tpl(
            "proofread",
            "Proofread",
            "Proofread the text below. Fix spelling, grammar, and unclear sentences, but keep my voice and meaning. Give me the corrected text, then a short list of the changes that matter.\n\n",
        ),
        tpl(
            "study-guide",
            "Study guide",
            "Turn the material below into a study guide: the key ideas in plain words, the terms to know with short definitions, and 5 practice questions with answers at the end.\n\n",
        ),
        tpl(
            "plan-task",
            "Plan a task",
            "Help me plan this task. Produce:\n1. A short problem statement\n2. A numbered step-by-step plan\n3. Risks or open questions\n\nTask:\n",
        ),
        tpl(
            "daily-standup",
            "Daily standup",
            "Draft a concise daily standup update with three sections:\n- Yesterday\n- Today\n- Blockers\n\nUse short bullets. Keep it under 8 lines total.\n\nNotes:\n",
        ),
    ]
}

/// Local built-ins that must be available even before `/api/commands` loads.
pub fn builtin_commands() -> Vec<SlashItem> {
    vec![SlashItem {
        trigger: "sort-my-chats".to_string(),
        title: "Sort my chats".to_string(),
        description: "Use the current model to group your chats into folders (Projects).".to_string(),
        kind: SlashKind::Builtin,
        body: String::new(),
    }]
}

/// Merges default templates, local built-ins and sidecar commands/skills.
/// Earlier entries win on trigger collisions (templates/built-ins first).
pub fn items(commands: &[Value]) -> Vec<SlashItem> {
    let mut out: Vec<SlashItem> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for item in default_templates().into_iter().chain(builtin_commands()) {
        seen.push(item.trigger.to_lowercase());
        out.push(item);
    }
    for cmd in commands {
        let name = cmd.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        let key = name.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let kind = match cmd.get("kind").and_then(Value::as_str).unwrap_or("command") {
            "skill" => SlashKind::Skill,
            _ => SlashKind::Command,
        };
        let desc = cmd.get("description").and_then(Value::as_str).unwrap_or("").trim().to_string();
        out.push(SlashItem {
            trigger: name.to_string(),
            title: format!("/{name}"),
            description: desc,
            kind,
            body: String::new(),
        });
    }
    out
}

/// Port of the original `findSlashTrigger`: returns `(start, end, query)` byte
/// offsets for a `/token` containing the caret, when the `/` sits at the start
/// of the input or after whitespace and is not inside an unclosed code fence.
pub fn find_trigger(value: &str, caret: usize) -> Option<(usize, usize, String)> {
    if caret > value.len() || !value.is_char_boundary(caret) {
        return None;
    }
    let bytes = value.as_bytes();
    let is_ws = |b: u8| b.is_ascii_whitespace();
    let mut end = caret;
    while end < bytes.len() && !is_ws(bytes[end]) {
        end += 1;
    }
    let mut start = caret;
    while start > 0 && !is_ws(bytes[start - 1]) {
        start -= 1;
    }
    if bytes.get(start).copied() != Some(b'/') {
        return None;
    }
    if start > 0 && !is_ws(bytes[start - 1]) {
        return None;
    }
    let before = &value[..start];
    if before.matches("```").count() % 2 == 1 {
        return None;
    }
    // `/usr/local` (a path) is not a command completion.
    if value[start + 1..end].contains('/') {
        return None;
    }
    // Keep the query on a char boundary even for odd caret input.
    let query = value[start + 1..end].to_string();
    Some((start, end, query))
}

/// Prefix matches first (trigger, then title), then substring matches.
pub fn filter(items: &[SlashItem], query: &str) -> Vec<SlashItem> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return items.to_vec();
    }
    let mut starts: Vec<SlashItem> = Vec::new();
    let mut contains: Vec<SlashItem> = Vec::new();
    for item in items {
        let trig = item.trigger.to_lowercase();
        let title = item.title.to_lowercase();
        if trig.starts_with(&q) || title.starts_with(&q) {
            starts.push(item.clone());
        } else if trig.contains(&q) || title.contains(&q) || item.description.to_lowercase().contains(&q) {
            contains.push(item.clone());
        }
    }
    starts.extend(contains);
    starts
}

/// Replaces the trigger range with the selected item's insert text. Returns
/// `(new_value, caret_byte_offset)`.
pub fn apply_selection(value: &str, start: usize, end: usize, insert: &str) -> (String, usize) {
    let start = start.min(value.len());
    let end = end.clamp(start, value.len());
    let before = &value[..start];
    let after = &value[end..];
    let mut next = String::with_capacity(value.len() + insert.len());
    next.push_str(before);
    next.push_str(insert);
    next.push_str(after);
    (next, start + insert.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_templates_builtin_and_sidecar_without_duplicates() {
        let items = items(&[
            json!({ "name": "sort-my-chats", "description": "dup", "kind": "command" }),
            json!({ "name": "review", "description": "Review a change", "kind": "command" }),
            json!({ "name": "pdf", "description": "Work with PDFs", "kind": "skill" }),
        ]);
        // 6 templates + 1 built-in + 2 unique sidecar entries (duplicate skipped).
        assert_eq!(items.len(), 9);
        assert!(items.iter().any(|i| i.trigger == "sort-my-chats" && i.kind == SlashKind::Builtin));
        let pdf = items.iter().find(|i| i.trigger == "pdf").unwrap();
        assert_eq!(pdf.kind, SlashKind::Skill);
        assert_eq!(pdf.title, "/pdf");
        assert_eq!(pdf.insert_text(), "/pdf ");
        let summarize = items.iter().find(|i| i.trigger == "summarize").unwrap();
        assert_eq!(summarize.kind, SlashKind::Template);
        assert!(summarize.insert_text().starts_with("Summarize the following"));
    }

    #[test]
    fn trigger_detection_matches_upstream_rules() {
        assert_eq!(find_trigger("/sort", 5), Some((0, 5, "sort".into())));
        assert_eq!(find_trigger("/", 1), Some((0, 1, "".into())));
        assert_eq!(find_trigger("please /sort my chats", 12), Some((7, 12, "sort".into())));
        // Cursor in the middle of the token still uses the whole token.
        assert_eq!(find_trigger("/sort-my-chats more", 5), Some((0, 14, "sort-my-chats".into())));
        // Paths and mid-word slashes are not triggers.
        assert_eq!(find_trigger("/usr/local", 10), None);
        assert_eq!(find_trigger("hello/review", 12), None);
        // No completion inside an open code fence.
        assert_eq!(find_trigger("```\n/sort", 9), None);
        assert_eq!(find_trigger("```\ncode\n```\n/sort", 18), Some((13, 18, "sort".into())));
    }

    #[test]
    fn filter_ranks_prefix_then_substring() {
        let all = items(&[json!({ "name": "chat-review", "description": "Review chats", "kind": "command" })]);
        let hits = filter(&all, "sort");
        assert_eq!(hits.first().map(|i| i.trigger.as_str()), Some("sort-my-chats"));
        let review = filter(&all, "review");
        assert_eq!(review.len(), 1);
        assert_eq!(review[0].trigger, "chat-review");
        assert!(filter(&all, "zzzz").is_empty());
        // Empty query shows everything, templates first.
        assert_eq!(filter(&all, "").len(), all.len());
    }

    #[test]
    fn selection_replaces_only_the_trigger_range() {
        let (next, caret) = apply_selection("hello /sort", 6, 11, "/sort-my-chats ");
        assert_eq!(next, "hello /sort-my-chats ");
        assert_eq!(caret, 21);
        let (next, caret) = apply_selection("/sum", 0, 4, "Summarize this:\n\n");
        assert_eq!(next, "Summarize this:\n\n");
        assert_eq!(caret, next.len());
        let (next, _) = apply_selection("/sort now", 0, 5, "/sort-my-chats ");
        assert_eq!(next, "/sort-my-chats  now");
    }
}
