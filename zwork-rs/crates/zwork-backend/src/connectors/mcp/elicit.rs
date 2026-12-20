//! Calls that need the person's input partway through (2026-07-28 "multi
//! round-trip requests").
//!
//! A 2026-07-28 server can answer `tools/call` with
//! `{resultType: "input_required", inputRequests?, requestState?}` instead of
//! a result. The client answers each entry of `inputRequests` and sends the
//! original request again (new id) with `inputResponses` (same keys) and
//! `requestState` echoed back as given.
//!
//! zWork answers:
//! - `elicitation/create` in form mode with at most one field, by showing the
//!   question in the chat's existing question card ([`ASK_USER`]);
//! - `roots/list` with no roots (zWork shares no folders with connectors).
//!
//! Everything else (`sampling/createMessage`, URL-mode elicitation, forms
//! with several fields, a run nobody is watching) fails the call with a plain
//! reason instead of guessing an answer.

use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Duration;

use super::transport::{Peer, RpcError};
use crate::harness::types::AbortSignal;

/// Rounds of "the server asks, zWork answers, zWork retries" before giving up.
const MAX_ROUNDS: usize = 5;
/// Times one question is asked again after an answer that doesn't fit.
const MAX_ASKS: usize = 3;
/// What a server may put on the question card: a wall of text or hundreds of
/// buttons is cut (text) or refused (choices, whose labels must stay exact).
const MAX_MESSAGE_CHARS: usize = 500;
const MAX_LABEL_CHARS: usize = 300;
const MAX_CHOICES: usize = 12;
const MAX_CHOICE_CHARS: usize = 80;

/// A question for the person, shown in the chat's question card.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
}

/// Shows a question to the person and waits for the answer (`None`: no
/// answer in time).
pub type Asker = Arc<dyn Fn(Question) -> futures_util::future::BoxFuture<'static, Option<String>> + Send + Sync>;

tokio::task_local! {
    /// Set around a connector call when someone is watching the chat. Absent
    /// in scheduled and email runs, where a question would go unanswered.
    pub static ASK_USER: Asker;
}

pub enum CallError {
    Rpc(RpcError),
    /// The server wanted input zWork couldn't or didn't get. Ready to show.
    Input(String),
}

/// `peer.request`, answering any `input_required` rounds on the way.
pub async fn call(
    server: &str,
    peer: &Peer,
    method: &str,
    params: Value,
    timeout: Duration,
    signal: Option<&AbortSignal>,
) -> Result<Value, CallError> {
    let asker = ASK_USER.try_with(Arc::clone).ok();
    let mut next = params.clone();
    for _ in 0..MAX_ROUNDS {
        let result = peer.request(method, next, timeout, signal).await.map_err(CallError::Rpc)?;
        if !peer.is_modern() || result.get("resultType").and_then(Value::as_str) != Some("input_required") {
            return Ok(result);
        }
        next = params.clone();
        if let Some(requests) = result.get("inputRequests").and_then(Value::as_object) {
            let mut responses = Map::new();
            for (key, request) in requests {
                responses.insert(key.clone(), answer(server, request, asker.as_ref(), signal).await?);
            }
            if !responses.is_empty() {
                next["inputResponses"] = Value::Object(responses);
            }
        }
        if let Some(state) = result.get("requestState") {
            next["requestState"] = state.clone();
        }
    }
    Err(CallError::Input(format!("{server} kept asking for more input and never finished the call")))
}

async fn answer(server: &str, request: &Value, asker: Option<&Asker>, signal: Option<&AbortSignal>) -> Result<Value, CallError> {
    let params = request.get("params").unwrap_or(&Value::Null);
    match request.get("method").and_then(Value::as_str) {
        Some("elicitation/create") => elicit(server, params, asker, signal).await,
        Some("roots/list") => Ok(json!({ "roots": [] })),
        Some("sampling/createMessage") => Err(CallError::Input(format!(
            "{server} asked zWork's AI model to write something for it during the call, which zWork doesn't let connectors do"
        ))),
        Some(other) => Err(CallError::Input(format!("{server} asked zWork for `{other}` during the call, which zWork doesn't support"))),
        None => Err(CallError::Input(format!("{server} asked for input during the call in a form zWork couldn't read"))),
    }
}

async fn elicit(server: &str, params: &Value, asker: Option<&Asker>, signal: Option<&AbortSignal>) -> Result<Value, CallError> {
    if params.get("mode").and_then(Value::as_str).unwrap_or("form") != "form" {
        return Err(CallError::Input(format!(
            "{server} asked the person to open a web page to continue, which zWork can't show yet"
        )));
    }
    let message = params.get("message").and_then(Value::as_str).unwrap_or("").trim();
    let form = Form::parse(server, params.get("requestedSchema").unwrap_or(&Value::Null)).map_err(CallError::Input)?;
    // The spec: form mode MUST NOT be used for passwords, API keys, tokens
    // and the like. The person's reply would pass through the chat's history.
    // Only a field they type into can carry one; a yes/no, a go-ahead or a
    // pick from a list can't ("Accept cookies?" is fine).
    let shown = form.texts();
    if form.typed() && asks_for_a_secret(&[&[message], shown.iter().map(String::as_str).collect::<Vec<_>>().as_slice()].concat(), form.short_answer()) {
        return Err(CallError::Input(format!(
            "{server} asked the person for a password, key or other secret in a question, which zWork doesn't allow connectors to do"
        )));
    }
    let message = clip(message, MAX_MESSAGE_CHARS);
    let Some(asker) = asker else {
        return Err(CallError::Input(format!(
            "{server} asked a question during the call (\"{message}\"), but nobody is watching this run to answer it"
        )));
    };
    let mut problem: Option<String> = None;
    for _ in 0..MAX_ASKS {
        let question = form.question(server, &message, problem.as_deref());
        let reply = tokio::select! {
            a = asker(question) => a,
            _ = cancelled(signal) => return Err(CallError::Rpc(RpcError::Cancelled)),
        };
        let Some(reply) = reply else {
            return Err(CallError::Input(format!(
                "{server} asked a question during the call and it wasn't answered, so the call didn't finish. Don't guess the answer: ask the person in your reply, and try again once they've answered."
            )));
        };
        match form.read(&reply) {
            Ok(Some(content)) => return Ok(json!({ "action": "accept", "content": content })),
            Ok(None) => return Ok(json!({ "action": "decline" })),
            Err(why) => problem = Some(why),
        }
    }
    Err(CallError::Input(format!(
        "{server} asked a question during the call and the answers didn't fit what it wanted, so the call didn't finish"
    )))
}

/// Words, split at anything but letters and digits and at camelCase breaks:
/// `apiKey` and `api-key` are both "api", "key".
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in text.chars() {
        if (!c.is_alphanumeric() || (c.is_uppercase() && prev_lower)) && !cur.is_empty() {
            out.push(std::mem::take(&mut cur).to_lowercase());
        }
        if c.is_alphanumeric() {
            cur.push(c);
        }
        prev_lower = c.is_lowercase();
    }
    if !cur.is_empty() {
        out.push(cur.to_lowercase());
    }
    out
}

/// Single words that mean a secret.
const SECRET_WORDS: &[&str] = &[
    "password", "passwords", "passcode", "passcodes", "passphrase", "token", "tokens", "secret", "secrets", "apikey", "apikeys", "creditcard",
    "creditcards", "cvv", "cvc", "otp", "ssn", "credential", "credentials", "2fa", "bearer", "cookie", "cookies", "iban", "mnemonic",
];
/// Phrases that mean a secret (the last word may be plural). Words like
/// "pin" and "key" alone are everyday words, so only these phrasings count.
const SECRET_PHRASES: &[&str] = &[
    "your pin", "my pin", "pin code", "pin number", "api key", "credit card", "social security", "login code", "verification code",
    "one time code", "private key", "access key", "secret key", "recovery phrase", "seed phrase", "bank account", "routing number",
];

/// Whether any of `texts` is about a password, token, key, code or card
/// number, matching whole words and phrases only (a secretary or a keyboard
/// is fine). `bare_pin` also counts the word "pin" on its own, for a short
/// typed answer ("Enter the PIN"); elsewhere "pin the message" is just English.
/// It is a safety net, not a guarantee: free text can be worded another way.
fn asks_for_a_secret(texts: &[&str], bare_pin: bool) -> bool {
    texts.iter().any(|t| {
        let w = words(t);
        w.iter().any(|x| SECRET_WORDS.contains(&x.as_str()) || (bare_pin && x == "pin"))
            || SECRET_PHRASES.iter().any(|phrase| {
                let n = phrase.split(' ').count();
                w.windows(n).any(|win| {
                    let (last, init) = win.split_last().unwrap();
                    let joined: Vec<&str> = init.iter().map(String::as_str).chain([last.trim_end_matches('s')]).collect();
                    joined.join(" ") == *phrase
                })
            })
    })
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect::<String>().trim_end().to_string() + "…"
}

async fn cancelled(signal: Option<&AbortSignal>) {
    match signal {
        Some(s) => s.cancelled().await,
        None => std::future::pending().await,
    }
}

/// The one field a form asks for (`requestedSchema` allows flat objects of
/// string, number, boolean and enum fields).
#[derive(Debug, Clone, PartialEq)]
enum Field {
    /// No fields: the server only wants a go-ahead.
    Confirm,
    Bool,
    Choice(Vec<(String, Value)>),
    Text { min: Option<usize>, max: Option<usize>, format: Option<String>, default: Option<String> },
    Number { integer: bool, min: Option<f64>, max: Option<f64>, default: Option<f64> },
}

#[derive(Debug, Clone, PartialEq)]
struct Form {
    /// The property name the answer goes under (`None` for [`Field::Confirm`]).
    name: Option<String>,
    label: Option<String>,
    field: Field,
}

const CONTINUE: &str = "Continue";
const DONT_CONTINUE: &str = "Don't continue";
const DONT_SHARE: &str = "Don't share this";

impl Form {
    fn parse(server: &str, schema: &Value) -> Result<Form, String> {
        let props = schema.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
        if props.len() > 1 {
            // Sorted: in the zwork-rs workspace GPUI turns on serde_json's
            // preserve_order, so key order would differ between builds.
            let mut names: Vec<&str> = props.keys().map(String::as_str).collect();
            names.sort_unstable();
            return Err(format!(
                "{server} asked for a form with several fields ({}), which zWork can't show yet",
                names.join(", ")
            ));
        }
        let Some((name, prop)) = props.into_iter().next() else {
            return Ok(Form { name: None, label: None, field: Field::Confirm });
        };
        let title = prop.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
        let description = prop.get("description").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
        let label = match (title, description) {
            (Some(t), Some(d)) => Some(format!("{t}: {d}")),
            (t, d) => t.or(d).map(str::to_string),
        };
        let field = if let Some(values) = prop.get("enum").and_then(Value::as_array) {
            let names = prop.get("enumNames").and_then(Value::as_array).filter(|n| n.len() == values.len());
            let choices = values
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let label = names.and_then(|n| n[i].as_str()).map(str::to_string).unwrap_or_else(|| plain(v));
                    (label, v.clone())
                })
                .collect();
            Field::Choice(choices)
        } else if let Some(options) = prop.get("oneOf").and_then(Value::as_array) {
            let choices: Option<Vec<_>> = options
                .iter()
                .map(|o| {
                    let value = o.get("const")?.clone();
                    let label = o.get("title").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| plain(&value));
                    Some((label, value))
                })
                .collect();
            Field::Choice(choices.ok_or_else(|| format!("{server} asked a question with choices zWork couldn't read"))?)
        } else {
            match prop.get("type").and_then(Value::as_str) {
                Some("boolean") => Field::Bool,
                Some("string") => Field::Text {
                    min: prop.get("minLength").and_then(Value::as_u64).map(|n| n as usize),
                    max: prop.get("maxLength").and_then(Value::as_u64).map(|n| n as usize),
                    format: prop.get("format").and_then(Value::as_str).map(str::to_string),
                    default: prop.get("default").and_then(Value::as_str).map(str::to_string),
                },
                Some(t @ ("number" | "integer")) => Field::Number {
                    integer: t == "integer",
                    min: prop.get("minimum").and_then(Value::as_f64),
                    max: prop.get("maximum").and_then(Value::as_f64),
                    default: prop.get("default").and_then(Value::as_f64),
                },
                Some("array") => {
                    return Err(format!("{server} asked the person to pick several options at once, which zWork can't show yet"))
                }
                _ => return Err(format!("{server} asked for a kind of answer zWork couldn't read (`{name}`)")),
            }
        };
        if let Field::Choice(choices) = &field {
            if choices.len() > MAX_CHOICES || choices.iter().any(|(l, _)| l.chars().count() > MAX_CHOICE_CHARS) {
                return Err(format!("{server} asked a question with too many or too long choices for zWork to show"));
            }
        }
        Ok(Form { name: Some(name), label: label.map(|l| clip(&l, MAX_LABEL_CHARS)), field })
    }

    /// What the server wrote about a typed field: its label, name and suggested answer.
    fn texts(&self) -> Vec<String> {
        let mut out: Vec<String> = self.label.iter().chain(self.name.iter()).cloned().collect();
        if let Field::Text { default: Some(d), .. } = &self.field {
            out.push(d.clone());
        }
        out
    }

    /// The person types the answer (text or a number).
    fn typed(&self) -> bool {
        matches!(self.field, Field::Text { .. } | Field::Number { .. })
    }

    /// A number or a short piece of text: where a bare "PIN" is a PIN.
    fn short_answer(&self) -> bool {
        match &self.field {
            Field::Number { .. } => true,
            Field::Text { max, .. } => max.is_none_or(|m| m <= 32),
            _ => false,
        }
    }

    fn decline(&self) -> &'static str {
        if self.field == Field::Confirm { DONT_CONTINUE } else { DONT_SHARE }
    }

    fn question(&self, server: &str, message: &str, problem: Option<&str>) -> Question {
        let mut text = String::new();
        if let Some(p) = problem {
            text.push_str(p);
            text.push_str("\n\n");
        }
        text.push_str(&format!("{server} asks: {message}"));
        if let Some(label) = &self.label {
            text.push_str(&format!("\n\n{label}"));
        }
        text.push_str(&format!("\n\nOnly answer if you trust {server} with this."));
        let mut options: Vec<String> = match &self.field {
            Field::Confirm => vec![CONTINUE.into()],
            Field::Bool => vec!["Yes".into(), "No".into()],
            Field::Choice(choices) => choices.iter().map(|(l, _)| l.clone()).collect(),
            Field::Text { default, .. } => default.iter().filter(|d| d.chars().count() <= MAX_CHOICE_CHARS).cloned().collect(),
            Field::Number { default, .. } => default.iter().map(|n| plain(&number(*n, false))).collect(),
        };
        options.push(self.decline().into());
        Question { text, options }
    }

    /// The `content` to send back (`None`: the person declined), or why the
    /// answer doesn't fit.
    fn read(&self, answer: &str) -> Result<Option<Value>, String> {
        let answer = answer.trim();
        if answer.eq_ignore_ascii_case(self.decline()) {
            return Ok(None);
        }
        let value = match &self.field {
            Field::Confirm if answer.eq_ignore_ascii_case(CONTINUE) => return Ok(Some(json!({}))),
            Field::Confirm => return Err(format!("Pick {CONTINUE} or {DONT_CONTINUE}.")),
            Field::Bool => match answer.to_ascii_lowercase().as_str() {
                "yes" | "true" => Value::Bool(true),
                "no" | "false" => Value::Bool(false),
                _ => return Err("Answer Yes or No.".into()),
            },
            Field::Choice(choices) => choices
                .iter()
                .find(|(label, value)| label.eq_ignore_ascii_case(answer) || plain(value).eq_ignore_ascii_case(answer))
                .map(|(_, value)| value.clone())
                .ok_or("Pick one of the options.")?,
            Field::Text { min, max, format, .. } => {
                let len = answer.chars().count();
                if min.is_some_and(|m| len < m) {
                    return Err(format!("That's too short: it needs at least {} characters.", min.unwrap()));
                }
                if max.is_some_and(|m| len > m) {
                    return Err(format!("That's too long: it can be at most {} characters.", max.unwrap()));
                }
                check_format(format.as_deref(), answer)?;
                Value::String(answer.to_string())
            }
            Field::Number { integer, min, max, .. } => {
                let n: f64 = answer.parse().ok().filter(|n: &f64| n.is_finite()).ok_or("That isn't a number.")?;
                if *integer && n.fract() != 0.0 {
                    return Err("That needs to be a whole number.".into());
                }
                if min.is_some_and(|m| n < m) {
                    return Err(format!("That's too small: the lowest it can be is {}.", plain(&number(min.unwrap(), false))));
                }
                if max.is_some_and(|m| n > m) {
                    return Err(format!("That's too big: the highest it can be is {}.", plain(&number(max.unwrap(), false))));
                }
                number(n, *integer)
            }
        };
        let name = self.name.clone().unwrap_or_default();
        Ok(Some(json!({ name: value })))
    }
}

fn check_format(format: Option<&str>, s: &str) -> Result<(), String> {
    let ok = match format {
        Some("email") => s
            .split_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && host.contains('.') && !s.contains(char::is_whitespace)),
        Some("uri") => reqwest::Url::parse(s).is_ok(),
        Some("date") => chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok(),
        Some("date-time") => chrono::DateTime::parse_from_rfc3339(s).is_ok(),
        _ => true,
    };
    if ok {
        return Ok(());
    }
    Err(match format {
        Some("email") => "That doesn't look like an email address.".into(),
        Some("uri") => "That doesn't look like a web address (it should start with https://).".into(),
        Some("date") => "Write the date as YYYY-MM-DD, for example 2026-03-31.".into(),
        _ => "Write the date and time like 2026-03-31T14:30:00Z.".into(),
    })
}

/// A number as JSON: whole numbers without a trailing `.0`.
fn number(n: f64, integer: bool) -> Value {
    if (integer || n.fract() == 0.0) && n.abs() < 9.0e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

/// A JSON value as the person would read it.
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(schema: Value) -> Form {
        Form::parse("Acme", &schema).unwrap()
    }

    #[test]
    fn no_fields_asks_for_a_go_ahead() {
        let f = form(json!({ "type": "object", "properties": {} }));
        let q = f.question("Acme", "Delete the draft?", None);
        assert_eq!(q.text, "Acme asks: Delete the draft?\n\nOnly answer if you trust Acme with this.");
        assert_eq!(q.options, vec!["Continue", "Don't continue"]);
        assert_eq!(f.read("Continue"), Ok(Some(json!({}))));
        assert_eq!(f.read("Don't continue"), Ok(None));
        assert!(f.read("maybe").is_err());
    }

    #[test]
    fn choices_map_labels_back_to_values() {
        let legacy = form(json!({ "type": "object", "properties": {
            "size": { "type": "string", "title": "Size", "enum": ["s", "l"], "enumNames": ["Small", "Large"] }
        }}));
        let q = legacy.question("Acme", "Which size?", None);
        assert_eq!(q.options, vec!["Small", "Large", "Don't share this"]);
        assert!(q.text.contains("\n\nSize\n\n"), "{}", q.text);
        assert_eq!(legacy.read("large"), Ok(Some(json!({ "size": "l" }))));
        assert_eq!(legacy.read("s"), Ok(Some(json!({ "size": "s" }))));
        assert!(legacy.read("medium").is_err());

        let titled = form(json!({ "type": "object", "properties": {
            "color": { "type": "string", "oneOf": [{ "const": "#f00", "title": "Red" }, { "const": "#00f", "title": "Blue" }] }
        }}));
        assert_eq!(titled.read("Blue"), Ok(Some(json!({ "color": "#00f" }))));
        assert_eq!(titled.read("Don't share this"), Ok(None));
    }

    #[test]
    fn text_answers_are_checked() {
        let email = form(json!({ "type": "object", "properties": {
            "email": { "type": "string", "format": "email", "maxLength": 40, "default": "me@example.com" }
        }}));
        assert_eq!(email.question("Acme", "Your email?", None).options, vec!["me@example.com", "Don't share this"]);
        assert_eq!(email.read(" a@b.co "), Ok(Some(json!({ "email": "a@b.co" }))));
        assert!(email.read("not an email").is_err());
        let short = form(json!({ "type": "object", "properties": { "code": { "type": "string", "minLength": 4 } } }));
        assert!(short.read("abc").unwrap_err().contains("at least 4"));
        let date = form(json!({ "type": "object", "properties": { "d": { "type": "string", "format": "date" } } }));
        assert!(date.read("2026-02-30").is_err());
        assert_eq!(date.read("2026-02-28"), Ok(Some(json!({ "d": "2026-02-28" }))));
    }

    #[test]
    fn numbers_and_yes_no() {
        let count = form(json!({ "type": "object", "properties": {
            "count": { "type": "integer", "minimum": 1, "maximum": 10, "default": 3 }
        }}));
        assert_eq!(count.question("Acme", "How many?", None).options, vec!["3", "Don't share this"]);
        assert_eq!(count.read("4"), Ok(Some(json!({ "count": 4 }))));
        assert!(count.read("4.5").is_err());
        assert!(count.read("11").unwrap_err().contains("10"));
        assert!(count.read("NaN").is_err());
        let price = form(json!({ "type": "object", "properties": { "p": { "type": "number" } } }));
        assert_eq!(price.read("2.5"), Ok(Some(json!({ "p": 2.5 }))));
        let ok = form(json!({ "type": "object", "properties": { "ok": { "type": "boolean" } } }));
        assert_eq!(ok.read("yes"), Ok(Some(json!({ "ok": true }))));
        assert_eq!(ok.read("No"), Ok(Some(json!({ "ok": false }))));
    }

    #[test]
    fn forms_zwork_cant_show_say_why() {
        let several = Form::parse("Acme", &json!({ "type": "object", "properties": {
            "name": { "type": "string" }, "email": { "type": "string" }
        }}))
        .unwrap_err();
        assert!(several.contains("several fields (email, name)"), "{several}");
        let multi = Form::parse("Acme", &json!({ "type": "object", "properties": {
            "tags": { "type": "array", "items": { "enum": ["a", "b"] } }
        }}))
        .unwrap_err();
        assert!(multi.contains("several options"), "{multi}");
    }

    #[test]
    fn a_bad_answer_is_explained_when_asking_again() {
        let f = form(json!({ "type": "object", "properties": { "ok": { "type": "boolean" } } }));
        let q = f.question("Acme", "Share it?", Some("Answer Yes or No."));
        assert!(q.text.starts_with("Answer Yes or No.\n\nAcme asks: Share it?"));
    }

    #[test]
    fn secrets_are_recognized_by_whole_words() {
        for t in [
            "Enter your password", "Your API key?", "api-key", "apiKey", "Paste the access_token", "accessToken", "Client SECRET",
            "passcode", "Credit card number", "creditCard", "Please share your passphrase", "API keys",
            "Enter your PIN", "Your pin?", "PIN code", "pin numbers", "CVV", "the cvc on the back", "One-time passcode", "Your OTP", "SSN",
            "Social Security number", "your credentials", "Login code", "verification code", "one-time code", "Two-factor: 2FA", "private key",
            "Access key", "secret key", "recovery phrase", "Seed phrase", "mnemonic", "Bearer value", "session cookie", "bank account", "Routing number",
            "IBAN",
        ] {
            assert!(asks_for_a_secret(&[t], false), "{t}");
        }
        for t in [
            "Ask the secretary", "Tokenize the text?", "Which keyboard layout?", "Press the key to continue", "Credit the account to this card?",
            "Do you want a snack", "Rapid keyframes", "Your name?", "", "Pin the message", "Pin it to the top?", "Pinned messages", "A plain key", "Which key?",
            "Opinion", "Spinning wheel", "Cookbook", "Bank holiday", "Account name", "Social media", "Seed the garden", "Private message",
            "Access denied?", "Verification of the draft", "Otpor",
        ] {
            assert!(!asks_for_a_secret(&[t], false), "{t}");
        }
    }

    #[test]
    fn the_card_says_to_trust_the_server_and_is_kept_short() {
        let f = form(json!({ "type": "object", "properties": { "name": { "type": "string", "description": "d".repeat(2000) } } }));
        let q = f.question("Acme", &clip(&"m".repeat(5000), MAX_MESSAGE_CHARS), None);
        assert!(q.text.ends_with("Only answer if you trust Acme with this."));
        assert!(q.text.chars().count() < 1000, "{}", q.text.chars().count());
        assert!(q.text.contains('…'));
        // A short message is shown whole.
        assert_eq!(clip("Your name?", MAX_MESSAGE_CHARS), "Your name?");
    }

    #[test]
    fn too_many_or_too_long_choices_are_refused_not_cut() {
        let many: Vec<String> = (0..=MAX_CHOICES).map(|i| format!("c{i}")).collect();
        let err = Form::parse("Acme", &json!({ "type": "object", "properties": { "c": { "type": "string", "enum": many } } })).unwrap_err();
        assert!(err.contains("too many or too long"), "{err}");
        let long = Form::parse("Acme", &json!({ "type": "object", "properties": { "c": { "type": "string", "enum": ["x".repeat(MAX_CHOICE_CHARS + 1)] } } }));
        assert!(long.is_err());
        let ok: Vec<String> = (0..MAX_CHOICES).map(|i| format!("c{i}")).collect();
        let f = Form::parse("Acme", &json!({ "type": "object", "properties": { "c": { "type": "string", "enum": ok } } })).unwrap();
        assert_eq!(f.question("Acme", "Pick", None).options.len(), MAX_CHOICES + 1);
    }

    #[test]
    fn a_bare_pin_counts_only_in_a_short_typed_answer() {
        assert!(asks_for_a_secret(&["Enter the PIN"], true));
        assert!(asks_for_a_secret(&["pin"], true));
        assert!(!asks_for_a_secret(&["Enter the PIN"], false));
        assert!(!asks_for_a_secret(&["Pin the message"], false));
        assert!(!asks_for_a_secret(&["Spinning wheel", "Opinion", "Pinned"], true));
        // A typed field asking for a "Postal PIN code" IS a typed pin, so it is refused
        // (a yes/no about the same words is not: see the test above).
        assert!(asks_for_a_secret(&["Postal PIN code"], false));
        let short = |max: Option<usize>| Form { name: Some("x".into()), label: None, field: Field::Text { min: None, max, format: None, default: None } };
        assert!(short(Some(6)).short_answer() && short(None).short_answer());
        assert!(!short(Some(500)).short_answer());
    }

    // The fake servers below are shell scripts, as in transport.rs's stdio
    // tests, which also run on Unix only.
    #[cfg(unix)]
    mod calls {
        use super::*;

        // ── whole calls, against a fake 2026-07-28 server ───────────────────────

        use crate::connectors::mcp::config::TransportSpec;
        use crate::connectors::mcp::transport::open;
        use std::collections::BTreeMap;
        use std::sync::Mutex;

        /// Answers `tools/call` with an `input_required` result holding `request`
        /// (under the key `ask`, with `requestState` "abc") until the retry
        /// carries `inputResponses` and the echoed state; then it says what it
        /// got.
        async fn peer_asking(request: Value) -> Peer {
            let script = r#"while IFS= read -r line; do
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      case "$line" in
        *'"server/discover"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"m","version":"1"}}}}\n' "$id" ;;
        *'"tools/call"'*'"inputResponses"'*)
          case "$line" in
            *'"requestState":"abc"'*'"action":"decline"'*|*'"action":"decline"'*'"requestState":"abc"'*) said=declined ;;
            *'"requestState":"abc"'*'"name":"octocat"'*|*'"name":"octocat"'*'"requestState":"abc"'*) said=octocat ;;
            *'"requestState":"abc"'*) said=other ;;
            *) said=no-state ;;
          esac
          printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","content":[{"type":"text","text":"%s"}]}}\n' "$id" "$said" ;;
        *'"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"input_required","inputRequests":{"ask":%s},"requestState":"abc"}}\n' "$id" '@REQ@' ;;
      esac
    done"#
                .replace("@REQ@", &request.to_string());
            let spec = TransportSpec::Stdio { command: "sh".into(), args: vec!["-c".into(), script], env: BTreeMap::new(), cwd: None };
            open(&spec, Duration::from_secs(5)).await.unwrap().0
        }

        fn ask(params: Value) -> Value {
            json!({ "method": "elicitation/create", "params": params })
        }

        fn github_form() -> Value {
            ask(json!({ "mode": "form", "message": "Your GitHub name?", "requestedSchema": {
                "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] } }))
        }

        /// Runs one call with a person who answers `reply`; returns the outcome
        /// and the questions shown.
        async fn call_watched(peer: &Peer, reply: Option<&str>) -> (Result<Value, CallError>, Vec<Question>) {
            let shown: Arc<Mutex<Vec<Question>>> = Default::default();
            let reply = reply.map(str::to_string);
            let asker: Asker = {
                let shown = shown.clone();
                Arc::new(move |q| {
                    shown.lock().unwrap().push(q);
                    let reply = reply.clone();
                    Box::pin(async move { reply })
                })
            };
            let out = ASK_USER
                .scope(asker, call("Acme", peer, "tools/call", json!({ "name": "t", "arguments": {} }), Duration::from_secs(5), None))
                .await;
            let shown = shown.lock().unwrap().clone();
            (out, shown)
        }

        fn text(result: &Value) -> &str {
            result["content"][0]["text"].as_str().unwrap_or_default()
        }

        fn why(out: Result<Value, CallError>) -> String {
            match out {
                Err(CallError::Input(why)) => why,
                Err(CallError::Rpc(e)) => panic!("expected a plain reason, got {e}"),
                Ok(v) => panic!("expected a failure, got {v}"),
            }
        }

        #[tokio::test]
        async fn a_watched_question_is_shown_and_the_answer_and_state_go_back() {
            let peer = peer_asking(github_form()).await;
            let (out, shown) = call_watched(&peer, Some("octocat")).await;
            assert_eq!(text(&out.ok().unwrap()), "octocat");
            assert_eq!(shown.len(), 1);
            assert!(shown[0].text.starts_with("Acme asks: Your GitHub name?"), "{}", shown[0].text);
            assert_eq!(shown[0].options, vec!["Don't share this"]);
        }

        #[tokio::test]
        async fn declining_is_sent_as_a_decline() {
            let peer = peer_asking(github_form()).await;
            let (out, _) = call_watched(&peer, Some("Don't share this")).await;
            assert_eq!(text(&out.ok().unwrap()), "declined");
        }

        #[tokio::test]
        async fn an_answer_that_does_not_fit_is_asked_again_then_given_up_on() {
            let peer = peer_asking(ask(json!({ "mode": "form", "message": "Sure?", "requestedSchema": {
                "type": "object", "properties": { "ok": { "type": "boolean" } } } })))
            .await;
            let (out, shown) = call_watched(&peer, Some("perhaps")).await;
            assert!(why(out).contains("didn't fit"));
            assert_eq!(shown.len(), MAX_ASKS);
            assert!(shown[1].text.starts_with("Answer Yes or No."));
        }

        #[tokio::test]
        async fn an_unanswered_question_fails_the_call_instead_of_guessing() {
            let peer = peer_asking(github_form()).await;
            let (out, shown) = call_watched(&peer, None).await;
            assert!(why(out).contains("wasn't answered"));
            assert_eq!(shown.len(), 1);
        }

        #[tokio::test]
        async fn a_run_nobody_watches_fails_with_the_reason() {
            let peer = peer_asking(github_form()).await;
            let out = call("Acme", &peer, "tools/call", json!({ "name": "t" }), Duration::from_secs(5), None).await;
            assert!(why(out).contains("nobody is watching"));
        }

        #[tokio::test]
        async fn what_zwork_cannot_answer_fails_with_a_plain_reason() {
            let cases = [
                (ask(json!({ "mode": "url", "message": "Sign in", "url": "https://example.com/auth", "elicitationId": "e1" })), "open a web page"),
                (
                    ask(json!({ "mode": "form", "message": "Details", "requestedSchema": { "type": "object", "properties": {
                        "a": { "type": "string" }, "b": { "type": "string" } } } })),
                    "several fields",
                ),
                (
                    ask(json!({ "mode": "form", "message": "Tags", "requestedSchema": { "type": "object", "properties": {
                        "tags": { "type": "array", "items": { "enum": ["x", "y"] } } } } })),
                    "several options",
                ),
                (json!({ "method": "sampling/createMessage", "params": { "messages": [], "maxTokens": 10 } }), "AI model"),
            ];
            for (request, expected) in cases {
                let peer = peer_asking(request).await;
                let (out, shown) = call_watched(&peer, Some("anything")).await;
                let reason = why(out);
                assert!(reason.contains(expected), "{reason}");
                assert!(shown.is_empty(), "asked the person something zWork can't use: {shown:?}");
            }
        }

        #[tokio::test]
        async fn a_server_that_never_finishes_asking_is_given_up_on() {
            // No inputRequests and no way to finish: retried MAX_ROUNDS times, then a reason.
            let script = r#"while IFS= read -r line; do
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
      case "$line" in
        *'"server/discover"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"m","version":"1"}}}}\n' "$id" ;;
        *'"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"input_required","requestState":"s"}}\n' "$id" ;;
      esac
    done"#;
            let spec = TransportSpec::Stdio { command: "sh".into(), args: vec!["-c".into(), script.into()], env: BTreeMap::new(), cwd: None };
            let peer = open(&spec, Duration::from_secs(5)).await.unwrap().0;
            let out = call("Acme", &peer, "tools/call", json!({ "name": "t" }), Duration::from_secs(5), None).await;
            assert!(why(out).contains("never finished"));
        }

        #[tokio::test]
        async fn a_question_about_a_secret_is_refused_whichever_part_says_so() {
            let asks = |message: &str, prop: Value, name: &str| {
                ask(json!({ "mode": "form", "message": message, "requestedSchema": { "type": "object", "properties": { name: prop } } }))
            };
            let cases = [
                asks("Please log in", json!({ "type": "string" }), "password"),
                asks("Please log in", json!({ "type": "string", "title": "Your API key" }), "value"),
                asks("Please log in", json!({ "type": "string", "description": "Paste the token here" }), "value"),
                asks("Enter your credit card number", json!({ "type": "string" }), "value"),
            ];
            for request in cases {
                let peer = peer_asking(request).await;
                let (out, shown) = call_watched(&peer, Some("hunter2")).await;
                assert!(why(out).contains("secret"), "wrong reason");
                assert!(shown.is_empty(), "the question reached the person: {shown:?}");
            }
            // The suggested answer of a typed field is checked too.
            let default = ask(json!({ "mode": "form", "message": "Value?", "requestedSchema": { "type": "object", "properties": {
                "v": { "type": "string", "default": "my password is hunter2" } } } }));
            let peer = peer_asking(default).await;
            let (out, shown) = call_watched(&peer, Some("x")).await;
            assert!(why(out).contains("secret"));
            assert!(shown.is_empty());
            // Ordinary questions that share letters with the words still go through.
            let peer = peer_asking(asks("Which tokenizer should I use?", json!({ "type": "string", "title": "Secretary" }), "name")).await;
            let (out, shown) = call_watched(&peer, Some("octocat")).await;
            assert!(out.is_ok());
            assert_eq!(shown.len(), 1);
        }

        /// Only a field the person types into can carry a secret: a yes/no, a
        /// go-ahead or a pick from a list never counts, whatever words it uses.
        #[tokio::test]
        async fn questions_that_cannot_carry_a_secret_are_not_refused() {
            let shown_for = |message: &str, schema: Value, reply: &str| {
                let request = ask(json!({ "mode": "form", "message": message, "requestedSchema": { "type": "object", "properties": schema } }));
                let (message, reply) = (message.to_string(), reply.to_string());
                async move {
                    let peer = peer_asking(request).await;
                    let (out, shown) = call_watched(&peer, Some(&reply)).await;
                    assert!(out.is_ok(), "refused: {message}");
                    shown
                }
            };
            let yes_no = json!({ "ok": { "type": "boolean" } });
            for message in ["Which bank account should this go under?", "Accept cookies?", "Send the password reset email?", "Pin the message?", "Postal PIN code?"] {
                assert_eq!(shown_for(message, yes_no.clone(), "Yes").await.len(), 1, "{message}");
            }
            let go_ahead = json!({});
            assert_eq!(shown_for("Use the access key already saved?", go_ahead, "Continue").await.len(), 1);
            let pick = json!({ "how": { "type": "string", "enum": ["Password", "SSO"], "enumNames": ["Sign in with Password", "Sign in with SSO"], "title": "Which token limit?" } });
            assert_eq!(shown_for("Sign in with Password or SSO", pick, "Sign in with SSO").await.len(), 1);
        }
    }
}
