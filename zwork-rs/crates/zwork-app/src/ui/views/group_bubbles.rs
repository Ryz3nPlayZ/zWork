//! A crew group chat as a thread of bubbles, as React's `GroupThread` and `GroupMessage` draw it:
//! yours on the right in ink, each member's on the left in a tint of their colour, runs by one
//! speaker drawn as one stack, a quiet time divider between runs, and "Seen by" under your last.

use super::*;
use crate::model::{Role, UiChat, UiMessage};

/// A gap this long between two messages starts a new run under a time divider (React's `CLUSTER_GAP_MS`).
const CLUSTER_GAP_MS: i64 = 15 * 60 * 1000;

/// Who a message belongs to in the thread: "me", a crew member's id, or someone in a shared room.
fn who(m: &UiMessage) -> String {
    match (m.role, m.speaker.as_deref()) {
        (Role::User, Some(s)) if s.starts_with(super::crew_extras::ROOM_PREFIX) => s.to_string(),
        (Role::User, _) => "me".into(),
        (_, s) => s.unwrap_or("?").to_string(),
    }
}

fn ms(ts: i64) -> i64 {
    if ts < 1_000_000_000_000 { ts * 1000 } else { ts }
}

fn local(ts: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp_millis(ms(ts)).map(|d| d.with_timezone(&chrono::Local))
}

/// Whether a time divider goes above a message: the first one, a long quiet gap, or a new day.
fn needs_divider(prev: Option<i64>, ts: i64) -> bool {
    match (prev.and_then(local), local(ts)) {
        (Some(a), Some(b)) => ms(ts) - ms(prev.unwrap_or(0)) >= CLUSTER_GAP_MS || a.date_naive() != b.date_naive(),
        (None, Some(_)) => true,
        _ => false,
    }
}

/// "Today 3:42 PM", "Yesterday 9:10 AM", "Mon 3:42 PM", "Dec 3, 3:42 PM": React's `dividerLabel`.
fn divider_label(ts: i64, now: chrono::DateTime<chrono::Local>) -> String {
    let Some(at) = local(ts) else { return String::new() };
    let time = crate::clock::clock_text(&at.format("%H:%M").to_string());
    match (now.date_naive() - at.date_naive()).num_days() {
        d if d <= 0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        d if d < 7 => format!("{} {time}", at.format("%a")),
        _ if at.format("%Y").to_string() == now.format("%Y").to_string() => format!("{}, {time}", at.format("%b %-d")),
        _ => format!("{}, {time}", at.format("%b %-d, %Y")),
    }
}

fn list_item(line: &str) -> bool {
    let t = line.trim_start();
    let rest = t.trim_start_matches(|c: char| c.is_ascii_digit());
    (t.len() > 1 && matches!(t.as_bytes()[0], b'-' | b'*' | b'+') && t.as_bytes()[1] == b' ')
        || t.starts_with("• ")
        || (rest.len() < t.len() && (rest.starts_with(". ") || rest.starts_with(") ")))
}

fn indented(line: &str) -> bool {
    (line.starts_with('\t') || line.starts_with("  ")) && !line.trim().is_empty()
}

fn fence(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

/// A reply as short bubbles, split at blank lines; code, lists and tables stay whole with the
/// sentence that introduces them, and a heading goes with what follows: React's `splitBubbles`.
pub(crate) fn split_bubbles(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.trim_start_matches('\n').trim_end().split('\n').collect();
    let mut chunks: Vec<String> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut in_fence = false;
    let flush = |cur: &mut Vec<&str>, chunks: &mut Vec<String>| {
        let t = cur.join("\n").trim_start_matches('\n').trim_end().to_string();
        if !t.trim().is_empty() {
            chunks.push(t);
        }
        cur.clear();
    };
    for (i, line) in lines.iter().enumerate() {
        if fence(line) {
            in_fence = !in_fence;
        }
        if !line.trim().is_empty() || in_fence {
            cur.push(line);
            continue;
        }
        let next = lines[i + 1..].iter().find(|l| !l.trim().is_empty());
        let prev = cur.iter().rev().find(|l| !l.trim().is_empty());
        let in_list = prev.is_some_and(|p| list_item(p) || indented(p));
        if next.is_some_and(|n| indented(n) || (in_list && list_item(n))) {
            cur.push(line);
        } else {
            flush(&mut cur, &mut chunks);
        }
    }
    flush(&mut cur, &mut chunks);
    let mut out: Vec<String> = Vec::new();
    for chunk in chunks {
        let Some(prev) = out.last_mut() else {
            out.push(chunk);
            continue;
        };
        let joins = list_item(&chunk) || chunk.starts_with('|') || chunk.starts_with('>') || fence(&chunk);
        let last_line = prev.lines().last().unwrap_or_default();
        let prev_leads = list_item(last_line) || prev.trim_end().ends_with(':') || prev.starts_with('|') || prev.starts_with('>');
        let heading = prev.starts_with('#') && !prev.contains('\n');
        if (joins && prev_leads) || heading {
            prev.push_str("\n\n");
            prev.push_str(&chunk);
        } else {
            out.push(chunk);
        }
    }
    if out.is_empty() { vec![String::new()] } else { out }
}

/// CSS `color-mix(in srgb, b t, a)`: a straight mix of the channels. (The motion helper mixes
/// in HSL, which walks the hue through yellow on the way from cream to teal.)
pub(crate) fn srgb_mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
}

fn luminance(c: Rgba) -> f32 {
    let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// A member's colour as text on `ground`: their own hue, moved toward `ink` until it reads at
/// 4.5:1 (React's `memberInk`).
pub(crate) fn member_ink(color: Rgba, ground: Rgba, ink: Rgba) -> Rgba {
    (0..=10).map(|i| srgb_mix(color, ink, i as f32 / 10.)).find(|c| contrast(*c, ground) >= 4.5).unwrap_or(ink)
}

/// Corner radii (top-left, top-right, bottom-right, bottom-left): 18px, 6px where a bubble
/// touches its neighbours in the stack.
fn corners(mine: bool, first: bool, last: bool) -> [f32; 4] {
    let (top, bottom) = (if first { 18. } else { 6. }, if last { 18. } else { 6. });
    if mine { [18., top, bottom, 18.] } else { [top, 18., 18., bottom] }
}

/// What goes above and below one message in the thread.
pub(crate) struct Slot {
    /// The time divider over it.
    pub divider: Option<String>,
    /// Space above it: 2px inside a run, 14px between runs.
    pub gap: f32,
    /// The first message shown.
    pub top: bool,
    first: bool,
    last: bool,
    /// "Seen by …" under it (your last message only).
    pub seen: Option<String>,
}

/// Every visible message's place in the thread, by index.
pub(crate) fn slots(chat: &UiChat, hidden: impl Fn(&UiMessage) -> bool, members: &[Value], replying: &[String]) -> Vec<Option<Slot>> {
    let now = chrono::Local::now();
    let shown: Vec<usize> = (0..chat.messages.len()).filter(|&i| !hidden(&chat.messages[i])).collect();
    let mut out: Vec<Option<Slot>> = (0..chat.messages.len()).map(|_| None).collect();
    let mut prev_ts: Option<i64> = None;
    let dividers: Vec<Option<String>> = shown
        .iter()
        .map(|&i| {
            let ts = chat.messages[i].created_at;
            let d = (ts > 0 && needs_divider(prev_ts, ts)).then(|| divider_label(ts, now));
            if ts > 0 {
                prev_ts = Some(ts);
            }
            d
        })
        .collect();
    let last_mine = shown.iter().rposition(|&i| who(&chat.messages[i]) == "me");
    for (k, &i) in shown.iter().enumerate() {
        let me = who(&chat.messages[i]);
        let joins_prev = k > 0 && who(&chat.messages[shown[k - 1]]) == me && dividers[k].is_none();
        let joins_next = k + 1 < shown.len() && who(&chat.messages[shown[k + 1]]) == me && dividers[k + 1].is_none();
        let seen = (Some(k) == last_mine).then(|| {
            // Who answered since your last message, or is answering now (React's "Seen by").
            let mut names: Vec<String> = Vec::new();
            let answered = shown[k + 1..].iter().map(|&j| who(&chat.messages[j])).chain(replying.iter().cloned());
            for w in answered {
                if w == "me" {
                    continue;
                }
                let name = match w.strip_prefix(super::crew_extras::ROOM_PREFIX) {
                    Some(person) => Some(person.to_string()),
                    None => members.iter().find(|m| s(m, "id") == w).map(|m| s(m, "name")),
                };
                if let Some(first) = name.as_deref().and_then(|n| n.split_whitespace().next()) {
                    if !names.iter().any(|n| n == first) {
                        names.push(first.to_string());
                    }
                }
            }
            names
        });
        let seen = seen.filter(|n| !n.is_empty()).map(|n| match n.as_slice() {
            [one] => format!("Seen by {one}"),
            [rest @ .., last] => format!("Seen by {} and {last}", rest.join(", ")),
            [] => String::new(),
        });
        out[i] = Some(Slot {
            gap: if k == 0 { 0. } else if joins_prev { 2. } else { 14. },
            top: k == 0,
            divider: dividers[k].clone(),
            first: !joins_prev,
            last: !joins_next,
            seen,
        });
    }
    out
}

impl Root {
    /// A message of a crew group chat as bubbles, or None when the chat's usual message draws it
    /// better: a reply with an error, a page being built or helpers at work, or someone else's.
    pub(crate) fn render_group_bubble(&self, chat_key: &str, chat: &UiChat, idx: usize, slot: &Slot, live: bool, prefix: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let m = chat.messages.get(idx)?;
        // Someone on another computer, or their crew: `render_room_message` draws those.
        if super::crew_extras::is_theirs(m) {
            return None;
        }
        let row = SharedString::from(format!("{prefix}_bubble_row"));
        // Shown on hover, beside the bubbles and never over them, and out of the layout (React's
        // absolute bar), so it takes no room from the bubbles.
        let mine = m.role == Role::User;
        let bar = div()
            .absolute()
            .top(px(0.))
            .when(mine, |d| d.right(relative(1.)).mr(px(8.)))
            .when(!mine, |d| d.left(relative(1.)).ml(px(8.)))
            .opacity(0.)
            .group_hover(row.clone(), |s| s.opacity(1.))
            // React's bar: a small raised panel.
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .p(px(2.))
            .child(self.group_bubble_actions(chat_key, chat, idx, live, window, cx));
        let bubble = |id: String, mine: bool, first: bool, last: bool, tint: Option<Rgba>| {
            let [tl, tr, br, bl] = corners(mine, first, last);
            let b = div()
                .id(SharedString::from(id))
                .min_w(px(0.))
                .max_w_full()
                .px(px(14.))
                .py(px(8.))
                .rounded_tl(px(tl))
                .rounded_tr(px(tr))
                .rounded_br(px(br))
                .rounded_bl(px(bl))
                .text_size(px(15.))
                .line_height(px(23.));
            if mine {
                b.bg(p.ink).text_color(p.paper)
            } else {
                let c = tint.unwrap_or(p.line);
                b.border_1()
                    .border_color(tint.map_or(p.line, |c| srgb_mix(p.line, c, 0.30)))
                    .bg(tint.map_or(p.paper_raised, |_| srgb_mix(p.paper_raised, c, 0.13)))
                    .text_color(p.ink)
            }
        };

        if m.role == Role::User {
            if who(m) != "me" {
                return None;
            }
            // Mentions of members show as a chip in their colour, made to read on the ink bubble.
            let mut line = div().flex().flex_wrap().whitespace_normal();
            for (text, member) in mention_parts(m.text.trim(), &self.crew_members) {
                line = line.child(match member.and_then(|c| super::crew::hex_color(&c)) {
                    Some(c) => div()
                        .rounded_full()
                        .px(px(6.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(member_ink(c, p.ink, p.paper))
                        .bg(alpha(c, 0.28))
                        .child(text)
                        .into_any_element(),
                    None => div().child(text).into_any_element(),
                });
            }
            let b = bubble(format!("{prefix}_me"), true, slot.first, slot.last, None).child(line);
            // Two caps, as React's max-w-[min(66%,520px)]: one style call would replace the other.
            let col = div().flex().justify_end().max_w(relative(0.66)).child(div().relative().max_w(px(520.)).child(b).child(bar));
            // Attached files sit above the bubble, on the right (React's chips, up to 78% wide).
            let files = (!m.attachments.is_empty()).then(|| {
                let mut row = div().flex().flex_wrap().justify_end().gap(px(8.)).mb(px(4.)).max_w(relative(0.78));
                for (ai, att) in m.attachments.iter().enumerate() {
                    row = row.child(self.render_attachment_chip(att, &format!("{prefix}_att{ai}"), false, cx));
                }
                row
            });
            let col = div().flex().flex_col().items_end().w_full().children(files).child(col);
            return Some(arrive(div().id(row).group(row_name(prefix)).flex().justify_end().w_full().child(col).into_any_element(), m, prefix));
        }

        // A reply with an error, a page being built or helpers at work keeps the chat's usual layout,
        // which shows those; thinking and steps sit above the bubbles, as in React.
        let other = m.error.is_some() || m.artifact_build.is_some() || !m.subagents.is_empty();
        if other || m.speaker.is_none() {
            return None;
        }
        let member = self.crew_members.iter().find(|c| m.speaker.as_deref() == Some(s(c, "id").as_str()));
        let tint = member.and_then(|c| super::crew::hex_color(&s(c, "color")));
        let name = member.map(|c| s(c, "name")).unwrap_or_else(|| "A former member".into());
        // Models sometimes copy the "Name:" label other members' lines carry; the face already says who.
        let text = m.text.trim();
        let label = format!("{name}:");
        let text = match text.get(..label.len()) {
            Some(head) if head.to_lowercase() == label.to_lowercase() => text[label.len()..].trim_start(),
            _ => text,
        };
        // Nothing written yet (only steps so far) means no bubble, as in React.
        let chunks = split_bubbles(text);
        let chunks: &[String] = if chunks.iter().all(|c| c.trim().is_empty()) { &[] } else { &chunks };
        let n = chunks.len();
        let mut col = div().relative().flex().flex_col().items_start().gap(px(2.)).min_w(px(0.)).max_w(px(520.));
        if slot.first {
            let ink = tint.map_or(p.ink_muted, |c| member_ink(c, p.paper, p.ink));
            col = col.child(div().mb(px(2.)).truncate().text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(name));
        }
        if !m.tools.is_empty() || !m.thinking.trim().is_empty() {
            // Still working while its member is replying and it is their newest reply (messages
            // you send meanwhile come after it).
            let working = m.speaker.as_ref().is_some_and(|sp| {
                self.group_replying(chat_key).contains(sp) && chat.messages.iter().rposition(|x| x.role == Role::Assistant && x.speaker.as_ref() == Some(sp)) == Some(idx)
            });
            col = col.child(self.render_process_panel(chat_key, idx, m, prefix, Some(working), window, cx).mb(px(4.)));
        }
        for (k, chunk) in chunks.iter().enumerate() {
            let md = crate::ui::markdown_view::render_markdown(chunk, &p, &format!("{prefix}_b{k}"), None, window, cx);
            col = col.child(bubble(format!("{prefix}_b{k}_box"), false, slot.first && k == 0, slot.last && k + 1 == n, tint).child(md));
        }
        let face = if slot.first {
            member.map_or_else(|| widgets::person_avatar("?", 28., &p), |c| super::crew_extras::face(c, 28.))
        } else {
            div().size(px(28.)).into_any_element()
        };
        let side = div().flex().min_w(px(0.)).max_w(relative(0.66)).child(col.child(div().absolute().top(px(if slot.first { 18. } else { 0. })).left(relative(1.)).child(bar)));
        Some(arrive(div().id(row).group(row_name(prefix)).flex().items_start().gap(px(10.)).w_full().child(div().flex_none().mt(px(2.)).child(face)).child(side).into_any_element(), m, prefix))
    }
}

/// A message that just arrived rises 4px into place over 240ms (React's `animate-bubble-in`); what
/// was already there when the chat opened doesn't move.
/// Always wrapped, so the tree never changes shape: what is already there when the chat opens runs
/// the animation without moving, and a message that turns "fresh" later (say, saved again when its
/// reply ends) has already finished it, so nothing plays twice.
fn arrive(el: AnyElement, m: &UiMessage, prefix: &str) -> AnyElement {
    let fresh = m.created_at > 0 && chrono::Utc::now().timestamp_millis() - ms(m.created_at) < 3_000;
    div()
        .w_full()
        .child(el)
        .with_animation(SharedString::from(format!("{prefix}_arrive")), Animation::new(std::time::Duration::from_millis(240)).with_easing(ease_smooth), move |d, t| {
            if fresh { d.relative().top(px((1. - t) * 4.)).opacity(t) } else { d }
        })
        .into_any_element()
}

fn row_name(prefix: &str) -> SharedString {
    SharedString::from(format!("{prefix}_bubble_row"))
}

/// "@Orla is it ready?" as ("@Orla", Some(color)), (" is it ready?", None): a member's name after
/// an @ (full or first name) becomes a chip.
fn mention_parts(text: &str, members: &[Value]) -> Vec<(String, Option<String>)> {
    let mut names: Vec<(String, String)> = Vec::new();
    for m in members {
        let name = s(m, "name").trim().to_string();
        if let Some(first) = name.split_whitespace().next() {
            names.push((name.clone(), s(m, "color")));
            if first != name {
                names.push((first.to_string(), s(m, "color")));
            }
        }
    }
    // Longest first, so "Orla Byrne" wins over "Orla".
    names.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    // React's word characters: an @ right after one ("bob@orla.com") isn't a mention, and a name
    // must end where the word does ("@Orla-x" isn't Orla).
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    while let Some(at) = rest.find('@') {
        let before = plain.chars().last().or_else(|| rest[..at].chars().last());
        plain.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let after_word = rest[..at].chars().last().or(before).is_some_and(word);
        let hit = (!after_word)
            .then(|| {
                names.iter().find(|(n, _)| {
                    after.is_char_boundary(n.len().min(after.len()))
                        && after.len() >= n.len()
                        && after[..n.len()].to_lowercase() == n.to_lowercase()
                        && !after[n.len()..].starts_with(word)
                })
            })
            .flatten();
        match hit {
            Some((n, color)) => {
                if !plain.is_empty() {
                    out.push((std::mem::take(&mut plain), None));
                }
                out.push((format!("@{}", &after[..n.len()]), Some(color.clone())));
                rest = &after[n.len()..];
            }
            None => {
                plain.push('@');
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        out.push((plain, None));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn splits_at_blank_lines_and_keeps_lists_whole() {
        assert_eq!(split_bubbles("Hi.\n\nFriday works."), ["Hi.", "Friday works."]);
        assert_eq!(split_bubbles("Three things:\n\n- one\n- two\n\nDone."), ["Three things:\n\n- one\n- two", "Done."]);
        assert_eq!(split_bubbles("```\na\n\nb\n```"), ["```\na\n\nb\n```"]);
        assert_eq!(split_bubbles("## Plan\n\nShip it."), ["## Plan\n\nShip it."]);
    }

    #[test]
    fn a_mention_becomes_a_chip() {
        let crew = [json!({ "name": "Orla", "color": "#3aa" })];
        let parts = mention_parts("@Orla is the page ready? mail me@x.com", &crew);
        assert_eq!(parts[0], ("@Orla".to_string(), Some("#3aa".to_string())));
        assert_eq!(parts[1].0, " is the page ready? mail me@x.com");
        assert_eq!(mention_parts("bob@orla.com", &crew).len(), 1);
        assert_eq!(mention_parts("@Orla-x", &crew), [("@Orla-x".to_string(), None)]);
    }

    #[test]
    fn a_name_reads_on_the_page() {
        let paper = rgb(0xf3efe7);
        let ink = rgb(0x1f1d1a);
        assert!(contrast(member_ink(rgb(0xf6c453), paper, ink), paper) >= 4.5);
    }

    #[test]
    fn a_long_gap_or_a_new_day_starts_a_run() {
        let t = 1_766_600_000_000;
        assert!(needs_divider(None, t));
        assert!(!needs_divider(Some(t), t + 60_000));
        assert!(needs_divider(Some(t), t + CLUSTER_GAP_MS));
    }
}
