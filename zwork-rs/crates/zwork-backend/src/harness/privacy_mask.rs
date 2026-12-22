//! Privacy mask (THE-127): before a request leaves the computer, swap API
//! keys, tokens, private keys, card numbers and US social security numbers
//! for placeholders like `[[secret-1]]`, then put the real values back in
//! everything the model sends back (text, thinking, tool-call arguments).
//!
//! Only values with a recognisable shape are masked, so ordinary text and code
//! read the same. Values live in memory for one request and are never logged.
//! Numbering follows first appearance, so the same history masks the same way
//! every turn and prompt caching keeps working.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

use regex::Regex;
use serde_json::Value;

use super::types::{
    AssistantContent, AssistantMessage, AssistantMessageEvent, AssistantMessageEventStream, Message,
    ThinkingContent, TranscriptContext, UserContent, UserMessageContent,
};

/// The Settings switch (`privacy_mask`, on by default), mirrored here so a
/// request never has to load settings.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// The user's saved API keys, mirrored the same way: masked wherever they
/// appear, whatever their shape.
static SAVED_KEYS: RwLock<Vec<String>> = RwLock::new(Vec::new());

pub fn configure(enabled: bool, saved_keys: impl IntoIterator<Item = String>) {
    ENABLED.store(enabled, Ordering::Relaxed);
    let keys: Vec<String> = saved_keys.into_iter().filter(|k| k.trim().len() >= 12).collect();
    *SAVED_KEYS.write().unwrap_or_else(|e| e.into_inner()) = keys;
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Secret,
    Card,
    Id,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Secret => "secret",
            Kind::Card => "card",
            Kind::Id => "id",
        }
    }
}

/// Patterns whose whole match (or group 1, when present) is a secret.
fn secret_patterns() -> &'static [Regex] {
    static P: OnceLock<Vec<Regex>> = OnceLock::new();
    P.get_or_init(|| {
        [
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
            r"\b(?:sk|rk)-[A-Za-z0-9_-]{20,}",
            r"\b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}",
            r"\bwhsec_[A-Za-z0-9+/=]{20,}",
            r"\bAIza[0-9A-Za-z_-]{30,}",
            r"\bgh[pousr]_[A-Za-z0-9]{30,}",
            r"\bgithub_pat_[A-Za-z0-9_]{40,}",
            r"\bglpat-[A-Za-z0-9_-]{20,}",
            r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
            r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
            r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
            r"(?i)\bbearer\s+([A-Za-z0-9._~+/=-]{20,})",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("valid secret pattern"))
        .collect()
    })
}

fn card_pattern() -> &'static Regex {
    static P: OnceLock<Regex> = OnceLock::new();
    // A run of digit groups split by single spaces or dashes; `find_cards`
    // looks for a card inside it.
    P.get_or_init(|| Regex::new(r"\b[0-9]+(?:[ -][0-9]+)*\b").expect("valid card pattern"))
}

fn ssn_pattern() -> &'static Regex {
    static P: OnceLock<Regex> = OnceLock::new();
    P.get_or_init(|| Regex::new(r"\b(\d{3})-(\d{2})-(\d{4})\b").expect("valid ssn pattern"))
}

fn placeholder_pattern() -> &'static Regex {
    static P: OnceLock<Regex> = OnceLock::new();
    P.get_or_init(|| Regex::new(r"\[\[(?:secret|card|id)-\d+\]\]").expect("valid placeholder pattern"))
}

fn luhn(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (i, d) in digits.iter().rev().enumerate() {
        let mut v = u32::from(*d);
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum % 10 == 0
}

/// Whether the digits start the way a real card network's numbers do: Visa,
/// Mastercard (51-55 and 2221-2720), Amex, Discover, JCB and Diners.
fn card_prefix(d: &str) -> bool {
    let n = |len: usize| d.get(..len).and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    d.starts_with('4')
        || (51..=55).contains(&n(2))
        || (2221..=2720).contains(&n(4))
        || matches!(n(2), 34 | 37 | 35 | 36 | 38 | 62 | 65)
        || n(4) == 6011
        || (644..=649).contains(&n(3))
        || (300..=305).contains(&n(3))
}

/// A card number: 13-19 digits with a card network's prefix and a valid Luhn
/// checksum, either unbroken or split the way cards are printed (4-4-4-4,
/// 4-6-5, 4-6-4, 4-4-4-4-x) with one kind of separator. Rows of numbers in a
/// table don't match those shapes, so they stay readable.
fn is_card(s: &str) -> bool {
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    if !(13..=19).contains(&digits.len()) || !card_prefix(&digits) {
        return false;
    }
    let seps: Vec<char> = s.chars().filter(|c| !c.is_ascii_digit()).collect();
    if let Some(first) = seps.first() {
        if seps.iter().any(|c| c != first) {
            return false;
        }
        let groups: Vec<usize> = s.split(*first).map(str::len).collect();
        let printed = matches!(groups.as_slice(), [4, 4, 4, 4] | [4, 6, 5] | [4, 6, 4] | [4, 4, 4, 4, 1..=3]);
        if !printed {
            return false;
        }
    }
    luhn(&digits.bytes().map(|b| b - b'0').collect::<Vec<u8>>())
}

/// Every card inside `text`, as byte ranges. Each run of digit groups is
/// tried window by window, longest first, so a card followed by its expiry or
/// security code, or two cards side by side, are each found. Four groups of
/// four digits with another group of four right beside them read as a row of
/// a table, not a card, and are left alone.
fn find_cards(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for run in card_pattern().find_iter(text) {
        let base = run.start();
        let mut groups: Vec<(usize, usize)> = Vec::new();
        let mut seps: Vec<u8> = Vec::new();
        let mut at = None;
        for (i, b) in run.as_str().bytes().enumerate() {
            match (b.is_ascii_digit(), at) {
                (true, None) => at = Some(i),
                (false, Some(s)) => {
                    groups.push((base + s, base + i));
                    seps.push(b);
                    at = None;
                }
                _ => {}
            }
        }
        if let Some(s) = at {
            groups.push((base + s, run.end()));
        }
        let len = |g: usize| groups[g].1 - groups[g].0;
        let mut i = 0;
        while i < groups.len() {
            let mut took = 0;
            for k in (1..=5.min(groups.len() - i)).rev() {
                let inner = &seps[i..i + k - 1];
                if inner.iter().any(|c| *c != inner[0]) {
                    continue;
                }
                if !is_card(&text[groups[i].0..groups[i + k - 1].1]) {
                    continue;
                }
                if k == 4 && (i..i + 4).all(|g| len(g) == 4) {
                    let sep = inner[0];
                    let before = i > 0 && len(i - 1) == 4 && seps[i - 1] == sep;
                    let after = i + 4 < groups.len() && len(i + 4) == 4 && seps[i + 3] == sep;
                    if before || after {
                        continue;
                    }
                }
                found.push((groups[i].0, groups[i + k - 1].1));
                took = k;
                break;
            }
            i += took.max(1);
        }
    }
    found
}

/// Signed thinking has to go back to the provider byte for byte, so it is
/// neither masked nor unmasked. A bare reasoning field name (how OpenAI-style
/// providers mark where thinking came from) is not a signature.
fn is_signed(t: &ThinkingContent) -> bool {
    t.thinking_signature
        .as_deref()
        .is_some_and(|s| !super::providers::openai_completions::is_reasoning_field(s))
}

fn is_ssn(area: &str, group: &str, serial: &str) -> bool {
    area != "000" && area != "666" && !area.starts_with('9') && group != "00" && serial != "0000"
}

/// One request's placeholders. Build with `new`, mask the context, then wrap
/// the stream with `unmask_stream`.
#[derive(Default)]
pub struct Mask {
    /// (real value, placeholder), in order of first appearance.
    pairs: Vec<(String, String)>,
    counts: [usize; 3],
    extra: Vec<String>,
}

impl Mask {
    pub fn new(request_key: Option<&str>) -> Self {
        let saved = SAVED_KEYS.read().unwrap_or_else(|e| e.into_inner()).clone();
        Self::with_keys(saved, request_key)
    }

    fn with_keys(mut extra: Vec<String>, request_key: Option<&str>) -> Self {
        extra.retain(|k| k.trim().len() >= 12);
        extra.extend(request_key.filter(|k| k.trim().len() >= 12).map(str::to_string));
        // Longest first, so a key that contains another is matched whole.
        extra.sort_by_key(|k| std::cmp::Reverse(k.len()));
        extra.dedup();
        Mask { extra, ..Mask::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    fn placeholder_for(&mut self, value: &str, kind: Kind) -> String {
        if let Some((_, p)) = self.pairs.iter().find(|(v, _)| v == value) {
            return p.clone();
        }
        let slot = kind as usize;
        self.counts[slot] += 1;
        let p = format!("[[{}-{}]]", kind.label(), self.counts[slot]);
        self.pairs.push((value.to_string(), p.clone()));
        p
    }

    /// The text with every sensitive value swapped for its placeholder.
    pub fn mask_text(&mut self, text: &str) -> String {
        let mut found: Vec<(usize, usize, Kind)> = Vec::new();
        for key in &self.extra {
            for (at, _) in text.match_indices(key.as_str()) {
                found.push((at, at + key.len(), Kind::Secret));
            }
        }
        for re in secret_patterns() {
            for c in re.captures_iter(text) {
                let m = c.get(1).or_else(|| c.get(0)).expect("match");
                found.push((m.start(), m.end(), Kind::Secret));
            }
        }
        for (start, end) in find_cards(text) {
            found.push((start, end, Kind::Card));
        }
        for c in ssn_pattern().captures_iter(text) {
            if is_ssn(&c[1], &c[2], &c[3]) {
                let m = c.get(0).expect("match");
                found.push((m.start(), m.end(), Kind::Id));
            }
        }
        if found.is_empty() {
            return text.to_string();
        }
        // Earliest first; at the same start the longest wins; overlaps drop.
        found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (start, end, kind) in found {
            if start < at {
                continue;
            }
            out.push_str(&text[at..start]);
            let p = self.placeholder_for(&text[start..end], kind);
            out.push_str(&p);
            at = end;
        }
        out.push_str(&text[at..]);
        out
    }

    fn mask_value(&mut self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.mask_text(s),
            Value::Array(items) => items.iter_mut().for_each(|i| self.mask_value(i)),
            Value::Object(map) => map.values_mut().for_each(|i| self.mask_value(i)),
            _ => {}
        }
    }

    fn mask_user_content(&mut self, blocks: &mut [UserContent]) {
        for b in blocks {
            if let UserContent::Text(t) = b {
                t.text = self.mask_text(&t.text);
            }
        }
    }

    /// Mask every message in order, so numbering follows first appearance.
    pub fn mask_context(&mut self, context: &mut TranscriptContext) {
        for message in &mut context.messages {
            match message {
                Message::System(s) => {
                    s.content = self.mask_text(&s.content);
                    for section in s.sections.iter_mut().flat_map(|m| m.values_mut()).flatten() {
                        *section = self.mask_text(section);
                    }
                }
                Message::User(u) => match &mut u.content {
                    UserMessageContent::Text(t) => *t = self.mask_text(t),
                    UserMessageContent::Blocks(b) => self.mask_user_content(b),
                },
                Message::ToolResult(r) => self.mask_user_content(&mut r.content),
                Message::Assistant(a) => {
                    for c in &mut a.content {
                        match c {
                            AssistantContent::Text(t) => t.text = self.mask_text(&t.text),
                            // Signed thinking must go back byte for byte.
                            AssistantContent::Thinking(t) if !is_signed(t) => {
                                t.thinking = self.mask_text(&t.thinking)
                            }
                            AssistantContent::Thinking(_) => {}
                            AssistantContent::ToolCall(tc) => self.mask_value(&mut tc.arguments),
                        }
                    }
                }
            }
        }
    }

    /// The text with every placeholder swapped back for its real value.
    /// `json` writes the value as it would appear inside a JSON string.
    fn unmask_with(&self, text: &str, json: bool) -> String {
        if self.pairs.is_empty() || !text.contains("[[") {
            return text.to_string();
        }
        placeholder_pattern()
            .replace_all(text, |c: &regex::Captures| {
                let p = &c[0];
                match self.pairs.iter().find(|(_, ph)| ph == p) {
                    Some((v, _)) if json => {
                        let quoted = serde_json::to_string(v).unwrap_or_default();
                        quoted[1..quoted.len() - 1].to_string()
                    }
                    Some((v, _)) => v.clone(),
                    None => p.to_string(),
                }
            })
            .into_owned()
    }

    pub fn unmask_text(&self, text: &str) -> String {
        self.unmask_with(text, false)
    }

    fn unmask_value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.unmask_text(s),
            Value::Array(items) => items.iter_mut().for_each(|i| self.unmask_value(i)),
            Value::Object(map) => map.values_mut().for_each(|i| self.unmask_value(i)),
            _ => {}
        }
    }

    pub fn unmask_message(&self, m: &mut AssistantMessage) {
        if self.pairs.is_empty() {
            return;
        }
        for c in &mut m.content {
            match c {
                AssistantContent::Text(t) => t.text = self.unmask_text(&t.text),
                AssistantContent::Thinking(t) if !is_signed(t) => t.thinking = self.unmask_text(&t.thinking),
                AssistantContent::Thinking(_) => {}
                AssistantContent::ToolCall(tc) => self.unmask_value(&mut tc.arguments),
            }
        }
        if let Some(e) = &mut m.error_message {
            *e = self.unmask_text(e);
        }
    }

    /// Put real values back into every event. Deltas hold back a trailing
    /// piece that could be the start of a placeholder until the next delta
    /// (or the block's end) shows whether it is one.
    pub fn unmask_stream(self, mut inner: AssistantMessageEventStream) -> AssistantMessageEventStream {
        if self.pairs.is_empty() {
            return inner;
        }
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        tokio::spawn(async move {
            let mut held: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
            while let Some(event) = inner.recv().await {
                let out = self.unmask_event(event, &mut held);
                for e in out {
                    if tx.send(e).await.is_err() {
                        return;
                    }
                }
            }
        });
        rx
    }

    fn unmask_event(
        &self,
        event: AssistantMessageEvent,
        held: &mut std::collections::HashMap<usize, String>,
    ) -> Vec<AssistantMessageEvent> {
        use AssistantMessageEvent as E;
        let fix = |mut m: AssistantMessage| {
            self.unmask_message(&mut m);
            m
        };
        match event {
            E::TextDelta { content_index, delta, partial } => {
                let d = self.release(held, content_index, &delta, false);
                vec![E::TextDelta { content_index, delta: d, partial: fix(partial) }]
            }
            E::ThinkingDelta { content_index, delta, partial } => {
                let d = self.release(held, content_index, &delta, false);
                vec![E::ThinkingDelta { content_index, delta: d, partial: fix(partial) }]
            }
            E::ToolcallDelta { content_index, delta, partial } => {
                let d = self.release(held, content_index, &delta, true);
                vec![E::ToolcallDelta { content_index, delta: d, partial: fix(partial) }]
            }
            E::TextEnd { content_index, content, partial } => {
                let partial = fix(partial);
                let mut out = Vec::new();
                if let Some(rest) = held.remove(&content_index).filter(|r| !r.is_empty()) {
                    out.push(E::TextDelta { content_index, delta: self.unmask_text(&rest), partial: partial.clone() });
                }
                out.push(E::TextEnd { content_index, content: self.unmask_text(&content), partial });
                out
            }
            E::ThinkingEnd { content_index, content, partial } => {
                let partial = fix(partial);
                let mut out = Vec::new();
                if let Some(rest) = held.remove(&content_index).filter(|r| !r.is_empty()) {
                    out.push(E::ThinkingDelta {
                        content_index,
                        delta: self.unmask_text(&rest),
                        partial: partial.clone(),
                    });
                }
                let signed = partial.content.get(content_index).and_then(|c| c.as_thinking()).is_some_and(is_signed);
                let content = if signed { content } else { self.unmask_text(&content) };
                out.push(E::ThinkingEnd { content_index, content, partial });
                out
            }
            E::ToolcallEnd { content_index, mut tool_call, partial } => {
                let partial = fix(partial);
                let mut out = Vec::new();
                if let Some(rest) = held.remove(&content_index).filter(|r| !r.is_empty()) {
                    out.push(E::ToolcallDelta {
                        content_index,
                        delta: self.unmask_with(&rest, true),
                        partial: partial.clone(),
                    });
                }
                self.unmask_value(&mut tool_call.arguments);
                out.push(E::ToolcallEnd { content_index, tool_call, partial });
                out
            }
            E::Start { partial } => vec![E::Start { partial: fix(partial) }],
            E::TextStart { content_index, partial } => vec![E::TextStart { content_index, partial: fix(partial) }],
            E::ThinkingStart { content_index, partial } => {
                vec![E::ThinkingStart { content_index, partial: fix(partial) }]
            }
            E::ToolcallStart { content_index, partial } => {
                vec![E::ToolcallStart { content_index, partial: fix(partial) }]
            }
            E::Done { reason, message } => {
                let message = fix(message);
                let mut out = self.flush(held, &message);
                out.push(E::Done { reason, message });
                out
            }
            E::Error { reason, error } => {
                let error = fix(error);
                let mut out = self.flush(held, &error);
                out.push(E::Error { reason, error });
                out
            }
        }
    }

    /// A stream that stops before a block's end (an error, Stop) still owes
    /// the reader whatever was held back: send it as a last delta.
    fn flush(
        &self,
        held: &mut std::collections::HashMap<usize, String>,
        message: &AssistantMessage,
    ) -> Vec<AssistantMessageEvent> {
        use AssistantMessageEvent as E;
        let mut indexes: Vec<usize> = held.keys().copied().collect();
        indexes.sort_unstable();
        indexes
            .into_iter()
            .filter_map(|i| {
                let rest = held.remove(&i).filter(|r| !r.is_empty())?;
                let partial = message.clone();
                Some(match message.content.get(i) {
                    Some(AssistantContent::Thinking(_)) => {
                        E::ThinkingDelta { content_index: i, delta: self.unmask_text(&rest), partial }
                    }
                    Some(AssistantContent::ToolCall(_)) => {
                        E::ToolcallDelta { content_index: i, delta: self.unmask_with(&rest, true), partial }
                    }
                    _ => E::TextDelta { content_index: i, delta: self.unmask_text(&rest), partial },
                })
            })
            .collect()
    }

    /// Join what was held back with the new delta, unmask what's certain, and
    /// hold back a tail that could still grow into a placeholder.
    fn release(
        &self,
        held: &mut std::collections::HashMap<usize, String>,
        index: usize,
        delta: &str,
        json: bool,
    ) -> String {
        let mut s = held.remove(&index).unwrap_or_default();
        s.push_str(delta);
        let cut = open_placeholder_start(&s);
        let rest = s.split_off(cut);
        if !rest.is_empty() {
            held.insert(index, rest);
        }
        self.unmask_with(&s, json)
    }
}

/// Puts real values back into one plain stream of text that arrives in pieces
/// (the Claude Code and Codex programs in `direct.rs`).
pub struct Unmasker {
    mask: Mask,
    held: std::collections::HashMap<usize, String>,
}

impl Unmasker {
    pub fn new(mask: Mask) -> Self {
        Unmasker { mask, held: Default::default() }
    }

    pub fn push(&mut self, text: &str) -> String {
        self.mask.release(&mut self.held, 0, text, false)
    }

    /// Whatever was held back when the text ended.
    pub fn finish(&mut self) -> String {
        self.mask.unmask_text(&self.held.remove(&0).unwrap_or_default())
    }
}

/// Where a trailing, possibly unfinished placeholder starts (`s.len()` if none).
fn open_placeholder_start(s: &str) -> usize {
    let Some(at) = s.rfind('[') else { return s.len() };
    // `[[secret-123]]` is at most this long; anything longer isn't one.
    let start = if at > 0 && s.as_bytes()[at - 1] == b'[' { at - 1 } else { at };
    let tail_full = &s[start..];
    let could_be = tail_full.len() <= 20
        && !tail_full.contains("]]")
        && tail_full.chars().all(|c| c == '[' || c == ']' || c == '-' || c.is_ascii_alphanumeric());
    if could_be {
        start
    } else {
        s.len()
    }
}

/// Mask `context` for one request when the switch is on. Returns the mask so
/// the reply can be unmasked; `None` when there was nothing to hide.
pub fn apply(context: &mut TranscriptContext, request_key: Option<&str>) -> Option<Mask> {
    if !enabled() {
        return None;
    }
    let mut mask = Mask::new(request_key);
    mask.mask_context(context);
    (!mask.is_empty()).then_some(mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::types::{StopReason, TextContent, ToolCall, UserMessage};

    fn card() -> &'static str {
        "4111 1111 1111 1111"
    }

    #[test]
    fn masks_shaped_secrets_cards_and_ssns_and_leaves_other_text() {
        let mut m = Mask::new(None);
        let text = format!(
            "key sk-ant-api03-abcdefghijklmnopqrstuvwx and card {} and ssn 123-45-6789; order 1234567890123 and phone 555-123-4567",
            card()
        );
        let out = m.mask_text(&text);
        assert_eq!(
            out,
            "key [[secret-1]] and card [[card-1]] and ssn [[id-1]]; order 1234567890123 and phone 555-123-4567"
        );
        assert_eq!(m.unmask_text(&out), text);
    }

    #[test]
    fn same_value_same_placeholder_and_bad_checksum_stays() {
        let mut m = Mask::new(None);
        let a = m.mask_text("ghp_abcdefghijklmnopqrstuvwxyz0123456789 then 4111 1111 1111 1112");
        let b = m.mask_text("again ghp_abcdefghijklmnopqrstuvwxyz0123456789");
        assert_eq!(a, "[[secret-1]] then 4111 1111 1111 1112");
        assert_eq!(b, "again [[secret-1]]");
        assert_eq!(m.mask_text("000-12-3456 and 666-12-3456"), "000-12-3456 and 666-12-3456");
    }

    #[test]
    fn bearer_keeps_the_word_and_saved_keys_are_masked_whatever_their_shape() {
        let mut m = Mask::with_keys(vec!["plainsavedkey12345".to_string()], Some("request-key-0000000"));
        let out = m.mask_text(
            "Authorization: Bearer abcdefghijklmnopqrstuvwxyz.123 uses plainsavedkey12345 and request-key-0000000",
        );
        assert_eq!(out, "Authorization: Bearer [[secret-1]] uses [[secret-2]] and [[secret-3]]");
    }

    #[test]
    fn private_key_blocks_mask_whole_and_restore_inside_json() {
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\ndef\n-----END OPENSSH PRIVATE KEY-----";
        let mut m = Mask::new(None);
        assert_eq!(m.mask_text(&format!("x {pem} y")), "x [[secret-1]] y");
        assert_eq!(m.unmask_with("\"[[secret-1]]\"", true), format!("{:?}", pem).replace("\\n", "\\n"));
        let parsed: String = serde_json::from_str(&m.unmask_with("\"[[secret-1]]\"", true)).unwrap();
        assert_eq!(parsed, pem);
    }

    #[test]
    fn context_masks_in_order_and_tool_arguments_too() {
        let key = "sk-proj-abcdefghijklmnopqrstuvwxyz";
        let mut ctx = TranscriptContext {
            messages: vec![
                Message::User(UserMessage { content: UserMessageContent::Text(format!("use {key}")), timestamp: 0 }),
                Message::Assistant(AssistantMessage {
                    content: vec![AssistantContent::ToolCall(ToolCall {
                        id: "t1".into(),
                        name: "bash".into(),
                        arguments: serde_json::json!({ "command": format!("curl -H 'x: {key}' -d '{}'", card()) }),
                        thought_signature: None,
                        namespace: None,
                    })],
                    ..AssistantMessage::pending(&crate::harness::test_support::default_model())
                }),
            ],
        };
        let mut m = Mask::new(None);
        m.mask_context(&mut ctx);
        let Message::User(u) = &ctx.messages[0] else { panic!() };
        assert_eq!(u.content.text(), "use [[secret-1]]");
        let Message::Assistant(a) = &ctx.messages[1] else { panic!() };
        let AssistantContent::ToolCall(tc) = &a.content[0] else { panic!() };
        assert_eq!(tc.arguments["command"], "curl -H 'x: [[secret-1]]' -d '[[card-1]]'");
    }

    #[test]
    fn held_back_tail_only_while_it_could_be_a_placeholder() {
        assert_eq!(open_placeholder_start("abc [[sec"), 4);
        assert_eq!(open_placeholder_start("abc ["), 4);
        assert_eq!(open_placeholder_start("abc [[secret-1]]"), 16);
        assert_eq!(open_placeholder_start("a [link](x)"), 11);
        assert_eq!(open_placeholder_start("arr[0] = 1"), 10);
        assert_eq!(open_placeholder_start("arr[i"), 3);
    }

    #[tokio::test]
    async fn stream_puts_values_back_across_split_deltas() {
        let key = "sk-proj-abcdefghijklmnopqrstuvwxyz";
        let mut m = Mask::new(None);
        assert_eq!(m.mask_text(key), "[[secret-1]]");
        let model = crate::harness::test_support::default_model();
        let mut partial = AssistantMessage::pending(&model);
        partial.content.push(AssistantContent::Text(TextContent { text: "Key: [[secret-1]]!".into(), text_signature: None }));
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        for d in ["Key: [[sec", "ret-1]", "]!"] {
            tx.send(AssistantMessageEvent::TextDelta { content_index: 0, delta: d.into(), partial: partial.clone() })
                .await
                .unwrap();
        }
        tx.send(AssistantMessageEvent::TextEnd { content_index: 0, content: "Key: [[secret-1]]!".into(), partial: partial.clone() })
            .await
            .unwrap();
        tx.send(AssistantMessageEvent::Done { reason: StopReason::Stop, message: partial.clone() }).await.unwrap();
        drop(tx);
        let mut out = m.unmask_stream(rx);
        let mut text = String::new();
        let mut done = None;
        while let Some(e) = out.recv().await {
            match e {
                AssistantMessageEvent::TextDelta { delta, partial, .. } => {
                    assert!(!partial.content[0].as_text().unwrap().text.contains("[["));
                    text.push_str(&delta)
                }
                AssistantMessageEvent::TextEnd { content, .. } => assert_eq!(content, format!("Key: {key}!")),
                AssistantMessageEvent::Done { message, .. } => done = Some(message),
                _ => {}
            }
        }
        assert_eq!(text, format!("Key: {key}!"));
        assert_eq!(done.unwrap().content[0].as_text().unwrap().text, format!("Key: {key}!"));
    }

    #[test]
    fn cards_need_a_network_prefix_and_a_printed_shape() {
        let mut m = Mask::new(None);
        // Mastercard 2-series, unbroken and printed.
        assert_eq!(m.mask_text("2221000000000009"), "[[card-1]]");
        assert_eq!(m.mask_text("Amex 3782 822463 10005."), "Amex [[card-2]].");
        // Luhn-valid but no card network starts with 9 or 1.
        assert_eq!(m.mask_text("9999 9999 9999 9995"), "9999 9999 9999 9995");
        // A row of a table: same digits as a card, but part of a longer run.
        let row = "1200 4111 1111 1111 1111 3400";
        assert_eq!(m.mask_text(row), row);
        // A card with its expiry or security code beside it, and two cards.
        let v = card();
        let mut m = Mask::new(None);
        assert_eq!(m.mask_text(&format!("card {v} 12/27")), "card [[card-1]] 12/27");
        assert_eq!(m.mask_text("Visa 4111111111111111 05/28 123"), "Visa [[card-2]] 05/28 123");
        assert_eq!(m.mask_text(&format!("card {v} 123")), "card [[card-1]] 123");
        assert_eq!(m.mask_text(&format!("exp 12/27 {v}")), "exp 12/27 [[card-1]]");
        assert_eq!(m.mask_text("2 4111111111111111"), "2 [[card-2]]");
        let two = format!("{} {}{}", "4111111111111111", "4242", "424242424242");
        assert_eq!(m.mask_text(&two), "[[card-2]] [[card-3]]");
        // Groups that aren't how cards are printed.
        assert_eq!(m.mask_text("41 1111 1111 1111 11"), "41 1111 1111 1111 11");
    }

    #[test]
    fn reasoning_field_names_are_not_signatures() {
        let mut ctx = TranscriptContext {
            messages: vec![Message::Assistant(AssistantMessage {
                content: vec![
                    AssistantContent::Thinking(ThinkingContent {
                        thinking: format!("the card is {}", card()),
                        thinking_signature: Some("reasoning_content".into()),
                        redacted: None,
                    }),
                    AssistantContent::Thinking(ThinkingContent {
                        thinking: format!("signed {}", card()),
                        thinking_signature: Some("abc123signature".into()),
                        redacted: None,
                    }),
                ],
                ..AssistantMessage::pending(&crate::harness::test_support::default_model())
            })],
        };
        let mut m = Mask::new(None);
        m.mask_context(&mut ctx);
        let Message::Assistant(a) = &ctx.messages[0] else { panic!() };
        assert_eq!(a.content[0].as_thinking().unwrap().thinking, "the card is [[card-1]]");
        assert_eq!(a.content[1].as_thinking().unwrap().thinking, format!("signed {}", card()));
    }

    #[tokio::test]
    async fn held_tail_comes_out_when_the_stream_stops_early() {
        let mut m = Mask::new(None);
        m.mask_text("sk-proj-abcdefghijklmnopqrstuvwxyz");
        let model = crate::harness::test_support::default_model();
        let mut partial = AssistantMessage::pending(&model);
        partial.content.push(AssistantContent::Text(TextContent { text: "see [[secr".into(), text_signature: None }));
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        tx.send(AssistantMessageEvent::TextDelta { content_index: 0, delta: "see [[secr".into(), partial: partial.clone() })
            .await
            .unwrap();
        tx.send(AssistantMessageEvent::Error { reason: StopReason::Aborted, error: partial }).await.unwrap();
        drop(tx);
        let mut out = m.unmask_stream(rx);
        let mut text = String::new();
        let mut ended = false;
        while let Some(e) = out.recv().await {
            match e {
                AssistantMessageEvent::TextDelta { delta, .. } => {
                    assert!(!ended, "held text must come before the error");
                    text.push_str(&delta)
                }
                AssistantMessageEvent::Error { .. } => ended = true,
                _ => {}
            }
        }
        assert!(ended);
        assert_eq!(text, "see [[secr");
    }

    #[tokio::test]
    async fn held_tail_that_never_closes_comes_out_at_the_end() {
        let mut m = Mask::new(None);
        m.mask_text("sk-proj-abcdefghijklmnopqrstuvwxyz");
        let model = crate::harness::test_support::default_model();
        let partial = AssistantMessage::pending(&model);
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        tx.send(AssistantMessageEvent::TextDelta { content_index: 0, delta: "see [[x".into(), partial: partial.clone() })
            .await
            .unwrap();
        tx.send(AssistantMessageEvent::TextEnd { content_index: 0, content: "see [[x".into(), partial }).await.unwrap();
        drop(tx);
        let mut out = m.unmask_stream(rx);
        let mut text = String::new();
        while let Some(e) = out.recv().await {
            if let AssistantMessageEvent::TextDelta { delta, .. } = e {
                text.push_str(&delta);
            }
        }
        assert_eq!(text, "see [[x");
    }
}
