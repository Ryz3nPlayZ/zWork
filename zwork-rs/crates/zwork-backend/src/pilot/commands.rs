//! One command per line, the grammar the quick-control model writes.
//! Ported from Freefall's line-command grammar (src/freefall/commands.py,
//! MIT, Copyright (c) 2026 Freefall contributors), narrowed to the commands
//! zWork's desktop driver can do by element: no pixel clicks, no drawing.
//!
//!     press #N            press a button, link, tab, checkbox or menu item
//!     type #N "text"      focus field N and type into it
//!     type "text"         type where the keyboard focus is
//!     key ctrl+s          a key or shortcut (also: press ctrl+s, press return)
//!     scroll down 3       up, down, left, right
//!     open "App"          open or bring an app forward
//!     wait 500            milliseconds
//!     point #N "label"    Guide mode: show where, never act
//!     say "..."           a short reply to the person, ends the turn
//!     done "..."          the task is finished
//!
//! Lenient with what models actually write: bullets, numbering, backticks,
//! code fences and smart quotes. Lines that don't start with a verb are prose
//! and are skipped.

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Press(u32),
    Type { element: Option<u32>, text: String },
    Key(String),
    Scroll { direction: String, amount: i32 },
    Open(String),
    Wait(u64),
    Point { element: u32, label: String },
    Say(String),
    Done(String),
}

impl Command {
    /// Plain words for the person's screen ("Press 12", "Type into 4").
    pub fn describe(&self) -> String {
        match self {
            Command::Press(n) => format!("press #{n}"),
            Command::Type { element: Some(n), text } => format!("type into #{n}: {}", short(text)),
            Command::Type { element: None, text } => format!("type: {}", short(text)),
            Command::Key(k) => format!("press {k}"),
            Command::Scroll { direction, amount } => format!("scroll {direction} {amount}"),
            Command::Open(app) => format!("open {app}"),
            Command::Wait(ms) => format!("wait {ms} ms"),
            Command::Point { element, label } => format!("point at #{element} {label}"),
            Command::Say(t) => format!("say: {t}"),
            Command::Done(t) => format!("done: {t}"),
        }
    }
}

fn short(t: &str) -> String {
    let s: String = t.chars().take(60).collect();
    if t.chars().count() > 60 { format!("{s}…") } else { s }
}

/// Parse a whole reply. Unknown lines are dropped.
pub fn parse(reply: &str) -> Vec<Command> {
    reply.lines().filter_map(parse_line).collect()
}

pub fn parse_line(raw: &str) -> Option<Command> {
    let line = clean(raw);
    let (verb, rest) = match line.split_once(char::is_whitespace) {
        Some((v, r)) => (v, r.trim()),
        None => (line.as_str(), ""),
    };
    match verb.to_ascii_lowercase().as_str() {
        "press" | "click" | "tap" => match element(rest) {
            Some((n, _)) => Some(Command::Press(n)),
            None if verb.eq_ignore_ascii_case("press") && !rest.is_empty() => Some(Command::Key(key_text(rest))),
            None => None,
        },
        "key" | "hotkey" | "keypress" => (!rest.is_empty()).then(|| Command::Key(key_text(rest))),
        "type" => match element(rest) {
            Some((n, after)) => Some(Command::Type { element: Some(n), text: quoted(after)? }),
            None => Some(Command::Type { element: None, text: quoted(rest)? }),
        },
        "scroll" => {
            let mut it = rest.split_whitespace();
            let direction = it.next()?.to_ascii_lowercase();
            if !matches!(direction.as_str(), "up" | "down" | "left" | "right") {
                return None;
            }
            let amount = it.next().and_then(|a| a.parse().ok()).unwrap_or(3);
            Some(Command::Scroll { direction, amount })
        }
        "open" | "launch" => {
            let app = quoted(rest).unwrap_or_else(|| rest.to_string());
            (!app.trim().is_empty()).then_some(Command::Open(app))
        }
        "wait" | "sleep" => Some(Command::Wait(rest.trim_end_matches("ms").trim().parse().ok()?)),
        "point" => {
            let (n, after) = element(rest)?;
            Some(Command::Point { element: n, label: quoted(after).unwrap_or_default() })
        }
        "say" => Some(Command::Say(quoted(rest).unwrap_or_else(|| rest.to_string()))),
        "done" => Some(Command::Done(quoted(rest).unwrap_or_else(|| rest.to_string()))),
        _ => None,
    }
}

/// Strip bullets, numbering, code fences, backticks and smart quotes.
fn clean(raw: &str) -> String {
    let mut s = raw.trim().replace(['“', '”'], "\"").replace(['‘', '’'], "'");
    s = s.trim_matches('`').trim().to_string();
    let s = s.trim_start_matches(|c: char| c == '-' || c == '*' || c == '•').trim_start();
    // "1." / "2)" numbering
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let s = if digits > 0 && matches!(s.as_bytes().get(digits), Some(b'.') | Some(b')')) { &s[digits + 1..] } else { s };
    s.trim().to_string()
}

/// `#12 rest` -> (12, "rest"). Also accepts a bare `12`.
fn element(s: &str) -> Option<(u32, &str)> {
    let t = s.trim_start().strip_prefix('#').unwrap_or(s.trim_start());
    let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    if end == 0 {
        return None;
    }
    Some((t[..end].parse().ok()?, t[end..].trim()))
}

/// The text between the first and last double quote, with \n and \" unescaped.
fn quoted(s: &str) -> Option<String> {
    let start = s.find('"')?;
    let end = s.rfind('"')?;
    if end <= start {
        return None;
    }
    Some(s[start + 1..end].replace("\\n", "\n").replace("\\\"", "\""))
}

fn key_text(s: &str) -> String {
    s.trim().trim_matches('"').replace(' ', "").to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_models_write() {
        let reply = "Sure, here goes:\n```\n1. press #12\n- type #4 \u{201c}hello world\u{201d}\n* key cmd+L\npress return\nscroll down\nopen \"Safari\"\nwait 300ms\npoint #7 \"Save\"\nsay \"Found it\"\ndone \"Sent\"\n```";
        assert_eq!(
            parse(reply),
            vec![
                Command::Press(12),
                Command::Type { element: Some(4), text: "hello world".into() },
                Command::Key("cmd+l".into()),
                Command::Key("return".into()),
                Command::Scroll { direction: "down".into(), amount: 3 },
                Command::Open("Safari".into()),
                Command::Wait(300),
                Command::Point { element: 7, label: "Save".into() },
                Command::Say("Found it".into()),
                Command::Done("Sent".into()),
            ]
        );
    }

    #[test]
    fn keeps_line_breaks_and_rejects_junk() {
        assert_eq!(parse_line("type \"a\\nb\""), Some(Command::Type { element: None, text: "a\nb".into() }));
        assert_eq!(parse_line("click the blue button"), None);
        assert_eq!(parse_line("scroll sideways"), None);
        assert_eq!(parse_line("open \"\""), None);
        assert_eq!(parse_line("type #3 no quotes"), None);
    }
}
