//! Search-and-load for connector (MCP) tools.
//!
//! A server with many tools would send every schema on every model call, which
//! costs tokens and makes models pick worse. Those servers start with their
//! tools off; the agent's `find_tools` call ranks them against what it needs
//! (BM25 over name, title and description) and switches on the best few.

use super::McpTool;
use crate::harness::agent_types::AgentTool;
use std::sync::Arc;

/// Servers with at most this many tools stay always on.
pub const ALWAYS_ON_MAX: usize = 8;
/// How many tools one search switches on.
pub const PER_SEARCH: usize = 5;

/// Tools from servers too big to send whole. Keeps the input order.
pub fn deferred(tools: &[Arc<McpTool>]) -> Vec<Arc<McpTool>> {
    let count = |server: &str| tools.iter().filter(|t| t.server == server).count();
    tools.iter().filter(|t| count(&t.server) > ALWAYS_ON_MAX).cloned().collect()
}

/// Breaks camelCase into words: "listEvents" -> "list Events",
/// "getHTTPResponse" -> "get HTTP Response". snake_case splits on '_' below.
fn split_camel(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next_lower) {
                out.push(' ');
            }
        }
        out.push(c);
    }
    out
}

fn words(text: &str) -> Vec<String> {
    split_camel(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(|w| {
            let w = w.to_lowercase();
            // "events" finds "event", "files" finds "file".
            match w.strip_suffix('s') {
                Some(stem) if stem.len() > 2 && !stem.ends_with('s') => stem.to_string(),
                _ => w,
            }
        })
        .collect()
}

/// The `n` tools that best match `query`, best first. Tools that share no word
/// with the query are left out.
pub fn rank(tools: &[Arc<McpTool>], query: &str, n: usize) -> Vec<Arc<McpTool>> {
    let docs: Vec<Vec<String>> = tools
        .iter()
        .map(|t| {
            // The name and title count twice: they say what the tool is for.
            let head = format!("{} {}", t.remote_name, t.title);
            let mut d = words(&head);
            d.extend(words(&head));
            d.extend(words(t.description()));
            d
        })
        .collect();
    let total = docs.len() as f64;
    let avg_len = (docs.iter().map(Vec::len).sum::<usize>() as f64 / total.max(1.0)).max(1.0);
    let mut terms = words(query);
    terms.sort();
    terms.dedup();
    let (k1, b) = (1.2, 0.75);
    let mut scored: Vec<(f64, usize)> = docs
        .iter()
        .enumerate()
        .map(|(i, doc)| {
            let score = terms
                .iter()
                .map(|term| {
                    let tf = doc.iter().filter(|w| *w == term).count() as f64;
                    if tf == 0.0 {
                        return 0.0;
                    }
                    let df = docs.iter().filter(|d| d.contains(term)).count() as f64;
                    let idf = (1.0 + (total - df + 0.5) / (df + 0.5)).ln();
                    idf * tf * (k1 + 1.0) / (tf + k1 * (1.0 - b + b * doc.len() as f64 / avg_len))
                })
                .sum::<f64>();
            (score, i)
        })
        .filter(|(score, _)| *score > 0.0)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(n).map(|(_, i)| tools[i].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(server: &str, name: &str, description: &str) -> Arc<McpTool> {
        Arc::new(McpTool::from_listing(server, &json!({ "name": name, "description": description })).unwrap())
    }

    #[test]
    fn only_big_servers_are_deferred() {
        let mut tools = vec![tool("notes", "read_note", "Read a note")];
        for i in 0..=ALWAYS_ON_MAX {
            tools.push(tool("calendar", &format!("tool_{i}"), "Something"));
        }
        let off = deferred(&tools);
        assert_eq!(off.len(), ALWAYS_ON_MAX + 1);
        assert!(off.iter().all(|t| t.server == "calendar"));
    }

    #[test]
    fn ranks_the_matching_tool_first_and_drops_the_rest() {
        let tools = vec![
            tool("cal", "list_calendars", "List the user's calendars."),
            tool("cal", "create_event", "Create a calendar event with a title, start and end time."),
            tool("cal", "delete_event", "Delete an event from a calendar."),
            tool("cal", "get_free_busy", "When people are free or busy."),
        ];
        let names = |q: &str| rank(&tools, q, 2).iter().map(|t| t.remote_name.clone()).collect::<Vec<_>>();
        assert_eq!(names("create a new event")[0], "create_event");
        assert_eq!(names("Delete events")[0], "delete_event");
        assert_eq!(names("is Sam free on Friday"), vec!["get_free_busy"]);
        assert!(names("weather in Paris").is_empty());
        assert_eq!(rank(&tools, "calendar event", 10).len(), 3);
    }

    #[test]
    fn camel_case_names_match_plain_words() {
        assert_eq!(words("getHTTPResponse"), vec!["get", "http", "response"]);
        assert_eq!(words("list_events v2Items"), vec!["list", "event", "v2", "item"]);
        let tools = vec![
            tool("cal", "createEvent", ""),
            tool("cal", "listEvents", ""),
            tool("cal", "listCalendars", ""),
        ];
        let found = rank(&tools, "list events", 3);
        assert_eq!(found[0].remote_name, "listEvents");
    }
}
