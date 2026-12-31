//! A reply written by another AI app on this computer (`crate::acp`).
//!
//! The run is driven like any other, with one difference: where a provider
//! would stream one model call, the app does the whole job, steps included.
//! So Stop, queued messages, reopening a chat mid-reply and saving all work as
//! usual. The app's steps are shown as they happen, and each one that changes
//! something passes zWork's own permission check first.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::{step_labels, TurnShared};
use crate::acp::{self, Client, Ready};
use crate::chatstore;
use crate::harness::agent_types::StreamFn;
use crate::harness::types::{
    AbortSignal, AssistantContent, AssistantMessage, AssistantMessageEvent as Event, Message, Model, StopReason,
    StreamOptions, TextContent, ThinkingContent, ToolCall, TranscriptContext, UserContent, UserMessageContent,
};
use crate::sync_util::Unpoison;
use crate::tools::{evaluate_tool_risk, Risk};

/// Most of the earlier conversation given to an app that starts fresh.
const EARLIER_MAX_CHARS: usize = 60_000;
/// Most of a step's output kept in the chat.
const OUTPUT_MAX_CHARS: usize = 20_000;

pub(super) struct OtherApp {
    ready: Ready,
    shared: Arc<TurnShared>,
    /// The app's own conversation to go on with, if this chat still matches it.
    resume: Option<String>,
    /// Kept between a reply and a message queued during it.
    live: tokio::sync::Mutex<Option<Live>>,
    /// The conversation the last finished reply belongs to.
    finished: std::sync::Mutex<Option<String>>,
}

struct Live {
    client: Client,
    session: String,
}

/// One thing the app did.
#[derive(Default)]
struct Step {
    /// The app's own name for it (`write`, `bash`, a connector's tool).
    tool: String,
    kind: String,
    input: Value,
    paths: Vec<String>,
    /// zWork's name and input for it, once shown.
    shown: Option<(String, Value)>,
    activity: Option<String>,
    /// What the person (or zWork's rules) decided about it.
    allowed: Option<bool>,
}

impl OtherApp {
    pub(super) fn new(ready: Ready, shared: Arc<TurnShared>, resume: Option<String>) -> Arc<Self> {
        Arc::new(OtherApp { ready, shared, resume, live: Default::default(), finished: Default::default() })
    }

    /// Stands in for a provider: the app answers the newest message.
    pub(super) fn stream(self: &Arc<Self>) -> StreamFn {
        let me = self.clone();
        Arc::new(move |model: Model, mut context: TranscriptContext, options: StreamOptions| {
            // "Hide keys and card numbers from AI models" covers this app too.
            let mask = crate::harness::privacy_mask::apply(&mut context, None);
            let (tx, rx) = mpsc::channel(64);
            let me = me.clone();
            tokio::spawn(async move {
                let stop = options.signal.unwrap_or_default();
                let mut reply = Reply::new(&model, tx);
                let ended = me.answer(&context, &stop, &mut reply).await;
                reply.finish(ended).await;
            });
            match mask {
                Some(mask) => mask.unmask_stream(rx),
                None => rx,
            }
        })
    }

    /// Remember which of the app's conversations this chat's newest answer
    /// belongs to, so the next message goes on from there.
    pub(super) fn remember(&self, answer_row: &str) {
        if let Some(session) = self.finished.lock_unpoisoned().take() {
            save_link(Link {
                chat: self.shared.chat_id.clone(),
                app: self.ready.app.id.into(),
                session,
                answer: answer_row.into(),
                folder: self.shared.cwd.clone(),
            });
        }
    }

    async fn answer(&self, context: &TranscriptContext, stop: &AbortSignal, reply: &mut Reply) -> Result<(), Ended> {
        let mut slot = self.live.lock().await;
        *self.finished.lock_unpoisoned() = None;
        reply.start().await?;
        let (mut live, fresh) = match slot.take() {
            Some(live) => (live, false),
            None => tokio::select! {
                opened = self.open() => opened.map_err(Ended::Failed)?,
                _ = stop.cancelled() => return Err(Ended::Stopped),
            },
        };
        let prompt = prompt_blocks(&context.messages, fresh);
        let asked = live.client.post("session/prompt", json!({ "sessionId": live.session, "prompt": prompt }));
        let result = tokio::select! {
            done = self.listen(&mut live, asked, reply) => done,
            _ = stop.cancelled() => Err(Ended::Stopped),
        };
        match result {
            Ok(()) => {
                *self.finished.lock_unpoisoned() = Some(live.session.clone());
                *slot = Some(live);
                Ok(())
            }
            Err(ended) => {
                let session = live.session.clone();
                live.client.stop(&session);
                Err(ended)
            }
        }
    }

    /// Start the app and open its conversation. The flag says it knows nothing
    /// of this chat yet.
    async fn open(&self) -> Result<(Live, bool), String> {
        let name = self.ready.app.name;
        let (mut client, about) = Client::start(&self.ready, &self.shared.cwd).await?;
        let place = json!({ "cwd": self.shared.cwd, "mcpServers": [] });
        let can_resume = !about["agentCapabilities"]["sessionCapabilities"]["resume"].is_null();
        let mut opened = None;
        if let Some(session) = self.resume.as_ref().filter(|_| can_resume) {
            let mut place = place.clone();
            place["sessionId"] = json!(session);
            // Gone from the app (deleted there, or another version): start fresh.
            if let Ok(info) = client.call("session/resume", place).await {
                opened = Some((session.clone(), info, false));
            }
        }
        let (session, info, fresh) = match opened {
            Some(o) => o,
            None => {
                let info = client.call("session/new", place).await?;
                let session = info["sessionId"].as_str().ok_or_else(|| acp::gone(name))?.to_string();
                (session, info, true)
            }
        };
        let current = |id: &str| {
            info["configOptions"].as_array().and_then(|all| {
                all.iter().find(|o| o["id"] == id).and_then(|o| o["currentValue"].as_str()).map(str::to_string)
            })
        };
        let set = |id: &str, value: &str| json!({ "sessionId": session, "configId": id, "value": value });
        let model = self.ready.model.as_str();
        if !model.is_empty()
            && current("model").as_deref() != Some(model)
            && client.call("session/set_config_option", set("model", model)).await.is_err()
        {
            return Err(format!("{name} doesn't offer {model} any more. Pick another model for it in Settings → Models."));
        }
        // Planning only reads. The app's own plan mode words its answer for
        // that; `decide` is what makes sure nothing is changed.
        let mode = match (self.shared.plan_mode, current("mode").as_deref()) {
            (true, _) => Some("plan"),
            (false, Some("plan")) => Some("build"),
            _ => None,
        };
        if let Some(mode) = mode {
            let _ = client.call("session/set_config_option", set("mode", mode)).await;
        }
        Ok((Live { client, session }, fresh))
    }

    /// Follow the app until it has answered request `asked`.
    async fn listen(&self, live: &mut Live, asked: u64, reply: &mut Reply) -> Result<(), Ended> {
        let name = self.ready.app.name;
        let mut steps: HashMap<String, Step> = HashMap::new();
        loop {
            let Some(msg) = live.client.next().await else { return Err(Ended::Failed(acp::gone(name))) };
            if let Some(answer) = acp::answer_to(&msg, asked) {
                let result = answer.map_err(|e| Ended::Failed(acp::in_plain_words(name, &e)))?;
                // Steps the app never closed would spin forever.
                for (id, step) in steps.iter_mut().filter(|(_, s)| s.activity.is_some()) {
                    self.finish_step(id, step, true, "").await;
                }
                match result["stopReason"].as_str().unwrap_or("") {
                    "cancelled" => return Err(Ended::Stopped),
                    "refusal" => return Err(Ended::Failed(format!("{name}'s model declined to answer this."))),
                    _ => {}
                }
                reply.message.usage.input = result["usage"]["inputTokens"].as_u64().unwrap_or(0);
                reply.message.usage.output = result["usage"]["outputTokens"].as_u64().unwrap_or(0);
                reply.message.usage.total_tokens = result["usage"]["totalTokens"].as_u64().unwrap_or(0);
                if !reply.answered {
                    reply.text(&format!("{name} finished without writing an answer.")).await?;
                }
                return Ok(());
            }
            let params = &msg["params"];
            match (msg["method"].as_str(), msg.get("id")) {
                (Some("session/update"), _) => self.update(&params["update"], &mut steps, reply).await?,
                (Some("session/request_permission"), Some(id)) => {
                    let allowed = self.permission(&params["toolCall"], &mut steps, reply).await?;
                    live.client.answer(id, chosen_option(&params["options"], allowed));
                }
                (Some(_), Some(id)) => live.client.refuse(id),
                _ => {}
            }
        }
    }

    async fn update(&self, u: &Value, steps: &mut HashMap<String, Step>, reply: &mut Reply) -> Result<(), Ended> {
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => reply.text(u["content"]["text"].as_str().unwrap_or("")).await,
            "agent_thought_chunk" => reply.thought(u["content"]["text"].as_str().unwrap_or("")).await,
            "plan" => {
                self.show_todos(&u["entries"]).await;
                Ok(())
            }
            "tool_call" | "tool_call_update" => {
                let Some(id) = u["toolCallId"].as_str() else { return Ok(()) };
                let step = steps.entry(id.to_string()).or_default();
                step.learn(u);
                let status = u["status"].as_str().unwrap_or("");
                let ended = matches!(status, "completed" | "failed");
                // The first message often comes before the app knows the details.
                if ended || !step.input.as_object().is_none_or(|o| o.keys().all(|k| k == "cwd")) {
                    self.show_step(id, step, reply).await?;
                }
                if ended {
                    self.finish_step(id, step, status == "completed", &output_of(u)).await;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The app asks before a step. zWork's own rules answer, or the person does.
    async fn permission(&self, call: &Value, steps: &mut HashMap<String, Step>, reply: &mut Reply) -> Result<bool, Ended> {
        let id = call["toolCallId"].as_str().unwrap_or("").to_string();
        let step = steps.entry(id.clone()).or_default();
        step.learn_from_question(call);
        self.show_step(&id, step, reply).await?;
        if let Some(already) = step.allowed {
            return Ok(already);
        }
        let allowed = self.decide(&id, step).await;
        step.allowed = Some(allowed);
        if allowed {
            self.start_activity(&id, step).await;
        }
        Ok(allowed)
    }

    async fn decide(&self, id: &str, step: &Step) -> bool {
        let shared = &self.shared;
        let Some((name, params)) = &step.shown else { return false };
        if only_reads(name) {
            return shared.permission_gate(name, Risk::Safe, id, params).await;
        }
        // Planning changes nothing, and a helper or a question of the app's own
        // can't be shown here, so it would wait forever.
        if shared.plan_mode || matches!(step.tool.as_str(), "task" | "question") {
            return false;
        }
        if crate::tools::home_scan::refuse(name, params).is_some() {
            return false;
        }
        let risk = match name.as_str() {
            "bash" => evaluate_tool_risk(name, params),
            "write" | "edit" => {
                let risky = step.paths.iter().find_map(|p| {
                    let full = Path::new(&shared.cwd).join(p).to_string_lossy().into_owned();
                    match evaluate_tool_risk(name, &json!({ "path": full })) {
                        Risk::Safe => None,
                        risk => Some(risk),
                    }
                });
                match risky {
                    Some(risk) => risk,
                    None if step.paths.is_empty() => Risk::Destructive { reason: "Change files".into() },
                    None => Risk::Safe,
                }
            }
            // A connector or add-on of the app's own: zWork can't tell what it does.
            _ => Risk::Destructive { reason: step_labels(name, params).0 },
        };
        shared.permission_gate(name, risk, id, params).await
    }

    /// Put the step in the chat, and wait until the chat has it: what follows
    /// (a question, a result) is attached to it.
    async fn show_step(&self, id: &str, step: &mut Step, reply: &mut Reply) -> Result<(), Ended> {
        if step.shown.is_some() {
            return Ok(());
        }
        let (name, params) = step.as_zwork_step(&self.shared.cwd);
        if name == "update_todos" {
            self.show_todos(&step.input["todos"]).await;
        }
        reply.step(id, &name, &params).await?;
        for _ in 0..200 {
            if self.shared.call_args.lock_unpoisoned().contains_key(id) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let asks_first = !only_reads(&name);
        step.shown = Some((name, params));
        if !asks_first {
            self.start_activity(id, step).await;
        }
        Ok(())
    }

    async fn start_activity(&self, id: &str, step: &mut Step) {
        let (Some((name, params)), None) = (&step.shown, &step.activity) else { return };
        let activity = format!("tool_{}_{}", name, uuid::Uuid::new_v4().simple());
        self.activity(id, &activity, &step_labels(name, params).0, false).await;
        step.activity = Some(activity);
    }

    async fn finish_step(&self, id: &str, step: &mut Step, ok: bool, output: &str) {
        let Some((name, params)) = step.shown.clone() else { return };
        // Closed already: some apps say "completed" twice.
        if !self.shared.call_args.lock_unpoisoned().contains_key(id) {
            return;
        }
        let declined = step.allowed == Some(false);
        if !declined {
            self.start_activity(id, step).await;
        }
        if let Some(activity) = step.activity.take() {
            self.activity(id, &activity, &step_labels(&name, &params).1, true).await;
        }
        let text = if declined { "Permission denied by user. Action aborted." } else { output };
        self.shared
            .send(json!({ "type": "tool_result", "tool": name, "ok": ok && !declined, "message": text, "tool_use_id": id }))
            .await;
        self.shared.call_args.lock_unpoisoned().remove(id);
        self.shared.traces.lock_unpoisoned().push(chatstore::tool_trace_entry(&name, &params, ok && !declined, text));
    }

    async fn activity(&self, step_id: &str, id: &str, label: &str, done: bool) {
        self.shared.upsert_activity(json!({ "id": id, "label": label, "done": done }));
        self.shared.persist().await;
        self.shared.send(json!({ "type": "activity", "id": id, "label": label, "done": done, "tool_use_id": step_id })).await;
    }

    async fn show_todos(&self, entries: &Value) {
        let todos: Vec<Value> = entries
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(i, t)| json!({ "id": (i + 1).to_string(), "content": t["content"], "status": t["status"] }))
            .collect();
        let _ = crate::tools::todos::execute_update_todos(&json!({ "todos": todos }), &self.shared.tx).await;
    }
}

/// Steps that only look at things. Everything else passes `decide`.
fn only_reads(name: &str) -> bool {
    matches!(name, "read" | "ls" | "find" | "grep" | "web_fetch" | "web_search" | "update_todos" | "read_skill")
}

impl Step {
    fn learn(&mut self, u: &Value) {
        if let (true, Some(title)) = (self.tool.is_empty(), u["title"].as_str()) {
            self.tool = title.to_string();
        }
        if let Some(kind) = u["kind"].as_str() {
            self.kind = kind.to_string();
        }
        if u["rawInput"].as_object().is_some_and(|o| !o.is_empty()) {
            self.input = u["rawInput"].clone();
        }
        self.learn_paths(u);
    }

    /// A question names the exact files, but its input is a summary (a diff),
    /// so it only fills in what the step didn't say itself.
    fn learn_from_question(&mut self, call: &Value) {
        if self.kind.is_empty() {
            self.learn(call);
        } else if self.input.as_object().is_none_or(|o| o.is_empty()) {
            self.input = call["rawInput"].clone();
        }
        self.learn_paths(call);
    }

    fn learn_paths(&mut self, u: &Value) {
        // A command's location is only the folder it runs in.
        if self.kind == "execute" {
            return;
        }
        let places = u["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str());
        let input = &u["rawInput"];
        let named = ["filePath", "filepath", "path"].iter().filter_map(|k| input[k].as_str());
        // One patch can touch many files.
        let patch = ["patchText", "patch"].iter().filter_map(|k| input[k].as_str()).flat_map(str::lines).filter_map(|l| {
            ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "].iter().find_map(|p| l.strip_prefix(p))
        });
        let found: Vec<String> = places.chain(named).chain(patch).map(|p| p.trim().to_string()).collect();
        for p in found {
            if !p.is_empty() && !self.paths.contains(&p) {
                self.paths.push(p);
            }
        }
    }

    /// zWork's own name and input for the step, so it reads, saves and is
    /// judged like zWork's own.
    fn as_zwork_step(&self, cwd: &str) -> (String, Value) {
        let text = |k: &str| self.input[k].as_str().filter(|s| !s.is_empty());
        let mut params = if self.input.is_object() { self.input.clone() } else { json!({}) };
        let name = match (self.kind.as_str(), self.tool.as_str()) {
            ("execute", _) => {
                if text("cwd").is_none() {
                    params["cwd"] = json!(cwd);
                }
                "bash"
            }
            ("edit" | "delete" | "move", tool) => {
                params["path"] = json!(self.paths.first().cloned().unwrap_or_default());
                if tool == "write" { "write" } else { "edit" }
            }
            ("read", "list") => {
                params["path"] = json!(text("path").unwrap_or(""));
                "ls"
            }
            ("read", _) => {
                params["path"] = json!(self.paths.first().cloned().unwrap_or_default());
                "read"
            }
            ("search", "glob") => "find",
            ("search", "list") => "ls",
            ("search", _) => "grep",
            ("fetch", _) if text("url").is_some() => "web_fetch",
            ("fetch", _) => "web_search",
            (_, "todowrite") => "update_todos",
            (_, "skill") => "read_skill",
            (_, tool) => {
                let safe: String = tool.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(60).collect();
                return (if safe.is_empty() { "a_step".into() } else { safe }, params);
            }
        };
        (name.to_string(), params)
    }
}

fn output_of(u: &Value) -> String {
    let said = u["rawOutput"]["output"].as_str().or_else(|| u["rawOutput"]["error"].as_str()).map(str::to_string);
    let text = said.unwrap_or_else(|| {
        let parts = u["content"].as_array().into_iter().flatten().filter_map(|c| c["content"]["text"].as_str());
        parts.collect::<Vec<_>>().join("\n")
    });
    text.chars().take(OUTPUT_MAX_CHARS).collect()
}

/// "Once" only: a standing yes would leave zWork out of the next step.
fn chosen_option(options: &Value, allowed: bool) -> Value {
    let kind = if allowed { "allow_once" } else { "reject_once" };
    match options.as_array().into_iter().flatten().find(|o| o["kind"] == kind) {
        Some(o) => json!({ "outcome": { "outcome": "selected", "optionId": o["optionId"] } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

// ── What the app is asked ───────────────────────────────────────────────────

/// The newest message, with the earlier conversation in front when the app
/// hasn't seen it.
fn prompt_blocks(messages: &[Message], fresh: bool) -> Vec<Value> {
    let split = messages.iter().rposition(|m| matches!(m, Message::Assistant(_) | Message::ToolResult(_))).map_or(0, |i| i + 1);
    let mut blocks = Vec::new();
    if let Some(earlier) = fresh.then(|| earlier_conversation(&messages[..split])).flatten() {
        blocks.push(json!({ "type": "text", "text": earlier }));
    }
    for m in &messages[split..] {
        let Message::User(user) = m else { continue };
        match &user.content {
            UserMessageContent::Text(text) => blocks.push(json!({ "type": "text", "text": text })),
            UserMessageContent::Blocks(parts) => blocks.extend(parts.iter().map(|p| match p {
                UserContent::Text(t) => json!({ "type": "text", "text": t.text }),
                UserContent::Image(i) => json!({ "type": "image", "data": i.data, "mimeType": i.mime_type }),
            })),
        }
    }
    blocks
}

fn earlier_conversation(messages: &[Message]) -> Option<String> {
    let mut kept: VecDeque<String> = VecDeque::new();
    let mut size = 0;
    for m in messages.iter().rev() {
        let line = match m {
            Message::User(u) => format!("Person: {}", u.content.text()),
            Message::Assistant(a) => format!("You: {}", a.text()),
            _ => continue,
        };
        if line.ends_with(": ") {
            continue;
        }
        size += line.chars().count();
        if size > EARLIER_MAX_CHARS {
            break;
        }
        kept.push_front(line);
    }
    (!kept.is_empty()).then(|| {
        let talk = Vec::from(kept).join("\n\n");
        format!("<earlier-conversation>\n{talk}\n</earlier-conversation>\n\nThat is what was said so far. The person's new message follows.")
    })
}

// ── What the chat is told ───────────────────────────────────────────────────

enum Ended {
    /// Stop was pressed, or nobody listens any more.
    Stopped,
    Failed(String),
}

/// The reply being written, as the events a provider would send.
struct Reply {
    message: AssistantMessage,
    tx: mpsc::Sender<Event>,
    open: Option<Open>,
    /// Something was said after the last step.
    answered: bool,
}

#[derive(PartialEq, Clone, Copy)]
enum Open {
    Text,
    Thought,
}

impl Reply {
    fn new(model: &Model, tx: mpsc::Sender<Event>) -> Self {
        Reply { message: AssistantMessage::pending(model), tx, open: None, answered: false }
    }

    async fn send(&self, event: Event) -> Result<(), Ended> {
        self.tx.send(event).await.map_err(|_| Ended::Stopped)
    }

    async fn start(&self) -> Result<(), Ended> {
        self.send(Event::Start { partial: self.message.clone() }).await
    }

    async fn text(&mut self, delta: &str) -> Result<(), Ended> {
        if delta.is_empty() {
            return Ok(());
        }
        self.answered |= !delta.trim().is_empty();
        self.switch_to(Open::Text).await?;
        let content_index = self.message.content.len() - 1;
        if let Some(AssistantContent::Text(t)) = self.message.content.last_mut() {
            t.text.push_str(delta);
        }
        self.send(Event::TextDelta { content_index, delta: delta.into(), partial: self.message.clone() }).await
    }

    async fn thought(&mut self, delta: &str) -> Result<(), Ended> {
        if delta.is_empty() {
            return Ok(());
        }
        self.switch_to(Open::Thought).await?;
        let content_index = self.message.content.len() - 1;
        if let Some(AssistantContent::Thinking(t)) = self.message.content.last_mut() {
            t.thinking.push_str(delta);
        }
        self.send(Event::ThinkingDelta { content_index, delta: delta.into(), partial: self.message.clone() }).await
    }

    async fn step(&mut self, id: &str, name: &str, params: &Value) -> Result<(), Ended> {
        self.close().await?;
        self.answered = false;
        let tool_call =
            ToolCall { id: id.into(), name: name.into(), arguments: params.clone(), thought_signature: None, namespace: None };
        self.message.content.push(AssistantContent::ToolCall(tool_call.clone()));
        let content_index = self.message.content.len() - 1;
        self.send(Event::ToolcallStart { content_index, partial: self.message.clone() }).await?;
        self.send(Event::ToolcallEnd { content_index, tool_call, partial: self.message.clone() }).await
    }

    async fn switch_to(&mut self, kind: Open) -> Result<(), Ended> {
        if self.open == Some(kind) {
            return Ok(());
        }
        self.close().await?;
        self.open = Some(kind);
        let content_index = self.message.content.len();
        match kind {
            Open::Text => {
                self.message.content.push(AssistantContent::Text(TextContent { text: String::new(), text_signature: None }));
                self.send(Event::TextStart { content_index, partial: self.message.clone() }).await
            }
            Open::Thought => {
                let empty = ThinkingContent { thinking: String::new(), thinking_signature: None, redacted: None };
                self.message.content.push(AssistantContent::Thinking(empty));
                self.send(Event::ThinkingStart { content_index, partial: self.message.clone() }).await
            }
        }
    }

    async fn close(&mut self) -> Result<(), Ended> {
        if self.open.take().is_none() {
            return Ok(());
        }
        let content_index = self.message.content.len() - 1;
        let partial = self.message.clone();
        let event = match &self.message.content[content_index] {
            AssistantContent::Text(t) => Event::TextEnd { content_index, content: t.text.clone(), partial },
            AssistantContent::Thinking(t) => Event::ThinkingEnd { content_index, content: t.thinking.clone(), partial },
            AssistantContent::ToolCall(_) => return Ok(()),
        };
        self.send(event).await
    }

    async fn finish(mut self, ended: Result<(), Ended>) {
        let _ = self.close().await;
        // The app already took its steps: a call left in here would be run again.
        self.message.content.retain(|c| !matches!(c, AssistantContent::ToolCall(_)));
        let mut message = self.message;
        let event = match ended {
            Ok(()) => {
                message.stop_reason = StopReason::Stop;
                Event::Done { reason: StopReason::Stop, message }
            }
            Err(ended) => {
                let (reason, why) = match ended {
                    Ended::Stopped => (StopReason::Aborted, "Stopped".to_string()),
                    Ended::Failed(why) => (StopReason::Error, why),
                };
                message.stop_reason = reason;
                message.error_message = Some(why);
                Event::Error { reason, error: message }
            }
        };
        let _ = self.tx.send(event).await;
    }
}

// ── Which of the app's conversations belongs to which chat ──────────────────

/// Kept beside the chats, not in them: a copy of a chat must not go on in the
/// same conversation as the original.
#[derive(Serialize, Deserialize, Clone)]
struct Link {
    chat: String,
    app: String,
    session: String,
    /// The chat's answer row the conversation ended with. Any other last
    /// answer (another model, a stopped reply, an edit) means they went apart.
    answer: String,
    folder: String,
}

const LINKS_KEPT: usize = 300;

fn links_path() -> std::path::PathBuf {
    crate::paths::home_dir().join("other_app_chats.json")
}

fn load_links() -> Vec<Link> {
    std::fs::read_to_string(links_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_link(link: Link) {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = WRITING.lock_unpoisoned();
    let mut links = load_links();
    links.retain(|l| l.chat != link.chat);
    links.push(link);
    let extra = links.len().saturating_sub(LINKS_KEPT);
    links.drain(..extra);
    if let Ok(text) = serde_json::to_vec(&links) {
        let _ = crate::paths::replace_private_file(&links_path(), &text);
    }
}

/// The app's conversation this chat can go on with: same app and folder, and
/// the chat's last answer is the one it ended with.
pub(super) fn conversation_for(app: &str, chat: &str, folder: &str, earlier: &[chatstore::ChatMessage]) -> Option<String> {
    let last = earlier.iter().rev().find(|m| m.role == "assistant")?;
    load_links()
        .into_iter()
        .find(|l| l.chat == chat && l.app == app && l.folder == folder && l.answer == last.id)
        .map(|l| l.session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::types::Message;

    fn step(tool: &str, kind: &str, input: Value) -> Step {
        let mut s = Step::default();
        s.learn(&json!({ "title": tool, "kind": kind, "rawInput": input }));
        s
    }

    #[test]
    fn steps_read_like_zworks_own() {
        let as_zwork = |s: Step| s.as_zwork_step("/work").0;
        assert_eq!(as_zwork(step("bash", "execute", json!({ "command": "ls" }))), "bash");
        assert_eq!(as_zwork(step("write", "edit", json!({ "filePath": "a.txt" }))), "write");
        assert_eq!(as_zwork(step("glob", "search", json!({ "pattern": "*" }))), "find");
        assert_eq!(as_zwork(step("webfetch", "fetch", json!({ "url": "https://a.b" }))), "web_fetch");
        assert_eq!(as_zwork(step("Acme: send mail!", "other", json!({}))), "Acme__send_mail_");
        assert!(!only_reads(&as_zwork(step("task", "other", json!({})))));
        let (_, params) = step("read", "read", json!({ "filePath": "/a/b.csv" })).as_zwork_step("/work");
        assert_eq!(params["path"], "/a/b.csv");
    }

    #[test]
    fn a_patch_names_every_file_it_touches() {
        let patch = "*** Begin Patch\n*** Update File: a.txt\n+x\n*** Delete File: /home/me/b.txt\n*** End Patch";
        assert_eq!(step("apply_patch", "edit", json!({ "patchText": patch })).paths, ["a.txt", "/home/me/b.txt"]);
    }

    #[test]
    fn the_app_hears_what_came_before_only_once() {
        let mut answer = AssistantMessage::pending(&crate::harness::test_support::model());
        answer.content.push(AssistantContent::Text(TextContent { text: "Paris.".into(), text_signature: None }));
        let talk = [Message::user_text("Capital of France?"), Message::Assistant(answer), Message::user_text("And Spain?")];
        let fresh = prompt_blocks(&talk, true);
        assert_eq!(fresh.len(), 2);
        let earlier = fresh[0]["text"].as_str().unwrap();
        assert!(earlier.contains("Person: Capital of France?") && earlier.contains("You: Paris.") && !earlier.contains("Spain"));
        assert_eq!(prompt_blocks(&talk, false), [json!({ "type": "text", "text": "And Spain?" })]);
    }
}

/// Whole replies through a stand-in program (`app/e2e/fake-opencode.mjs`).
#[cfg(all(test, unix))]
mod reply_tests {
    use super::super::run_state;
    use super::super::tests::{test_run_model, test_shared};
    use super::super::{drive_durable, AgentMessage};
    use super::*;
    use crate::acp::APPS;
    use std::path::PathBuf;
    use std::time::Duration;

    struct Place {
        home: PathBuf,
        work: PathBuf,
        prev: Option<String>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl Place {
        fn new() -> Place {
            let lock = crate::paths::HOME_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let prev = std::env::var("ZWORK_HOME").ok();
            // Not in the temp folder's own top level: zWork may write there freely.
            let home = std::env::temp_dir().join(format!("zwork-app-{}", uuid::Uuid::new_v4().simple()));
            let work = home.join("work");
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("fake-opencode.log"), "").unwrap();
            std::env::set_var("ZWORK_HOME", &home);
            Place { home, work, prev, _lock: lock }
        }

        fn log(&self) -> Vec<Value> {
            let text = std::fs::read_to_string(self.work.join("fake-opencode.log")).unwrap();
            text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        }

        fn heard(&self, method: &str) -> usize {
            self.log().iter().filter(|m| m["method"] == method).count()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            match self.prev.take() {
                Some(p) => std::env::set_var("ZWORK_HOME", p),
                None => std::env::remove_var("ZWORK_HOME"),
            }
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    #[derive(Clone, Default)]
    struct Ask {
        model: &'static str,
        plan: bool,
        resume: Option<String>,
        /// How the person answers zWork's questions.
        say_yes: bool,
        /// Press Stop once this shows up in the reply.
        stop_at: Option<&'static str>,
    }

    /// Send `text` in a new chat; returns the events and the saved answer.
    async fn send(place: &Place, text: &str, ask: Ask) -> (Vec<Value>, String, Arc<TurnShared>) {
        let (tx, mut rx) = mpsc::channel(1000);
        let mut shared = test_shared(tx);
        {
            let s = Arc::get_mut(&mut shared).unwrap();
            s.cwd = place.work.to_string_lossy().into_owned();
            s.auto_approve = false;
            s.plan_mode = ask.plan;
        }
        let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../app/e2e/fixtures/bin/opencode");
        let ready = Ready { app: &APPS[0], program, model: ask.model.into() };
        let app = OtherApp::new(ready, shared.clone(), ask.resume.clone());
        let model = super::super::build_model(&super::super::resolve_model("app:opencode", &Default::default()), "opencode", None);
        let run = test_run_model("app:opencode", model);
        let chat = shared.chat_id.clone();
        let stop_at = ask.stop_at;
        let watch = tokio::spawn(async move {
            let mut events = Vec::new();
            while let Some(e) = rx.recv().await {
                if e["type"] == "permission" {
                    run_state::resolve_gate(e["gate_id"].as_str().unwrap(), ask.say_yes);
                }
                if stop_at.is_some_and(|s| e["text"].as_str().is_some_and(|t| t.contains(s))) {
                    assert!(run_state::request_stop(&chat).await.requested);
                }
                let last = e["type"] == "test_end";
                events.push(e);
                if last {
                    break;
                }
            }
            events
        });
        let prompt = AgentMessage::user_text(text);
        drive_durable(&shared, &run, &[], app.stream(), "", prompt, Vec::new(), &[]).await;
        shared.persist().await;
        app.remember(&shared.assistant_row());
        shared.send(json!({ "type": "test_end" })).await;
        let events = tokio::time::timeout(Duration::from_secs(10), watch).await.unwrap().unwrap();
        let saved = chatstore::get(&shared.chat_id).unwrap();
        let answer = chatstore::content_to_text(&saved.messages.last().unwrap().content);
        (events, answer, shared)
    }

    fn kinds(events: &[Value]) -> Vec<&str> {
        events.iter().filter_map(|e| e["type"].as_str()).collect()
    }

    fn at(events: &[Value], kind: &str) -> usize {
        kinds(events).iter().position(|k| *k == kind).unwrap_or_else(|| panic!("no {kind} in {:?}", kinds(events)))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[allow(clippy::await_holding_lock)]
    async fn a_risky_step_asks_the_person_first() {
        let place = Place::new();
        let (events, answer, shared) = send(&place, "[oc:step]", Ask { say_yes: true, ..Default::default() }).await;
        assert_eq!(answer, "It says **from-opencode**.", "only what came after the step is the answer");
        let order = ["thinking_delta", "tool_use", "permission", "activity", "tool_result", "test_end"].map(|k| at(&events, k));
        assert!(order.is_sorted(), "{:?}", kinds(&events));
        let used = &events[at(&events, "tool_use")];
        assert_eq!((used["name"].as_str(), used["input"]["cwd"].as_str()), (Some("bash"), shared.cwd.as_str().into()));
        assert_eq!(events[at(&events, "tool_result")]["ok"], true);
        assert_eq!(shared.traces.lock_unpoisoned().len() + chatstore::get(&shared.chat_id).unwrap().messages.last().unwrap().tool_trace.len(), 1);
        let rules = place.log()[0]["rules"].as_str().unwrap().to_string();
        assert!(rules.contains("\"bash\":\"ask\"") && rules.contains("\"edit\":\"ask\""));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[allow(clippy::await_holding_lock)]
    async fn a_no_is_a_no_and_the_app_goes_on() {
        let place = Place::new();
        let (events, answer, _) = send(&place, "[oc:step]", Ask::default()).await;
        assert_eq!(answer, "All right, I left it alone.");
        assert_eq!(events[at(&events, "tool_result")]["ok"], false);
        assert!(!kinds(&events).contains(&"activity"), "nothing ran");
        // Its own connectors ask too: zWork can't tell what they do.
        let (events, answer, _) = send(&place, "[oc:mail]", Ask::default()).await;
        assert_eq!(answer, "Not sent.");
        assert!(kinds(&events).contains(&"permission"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[allow(clippy::await_holding_lock)]
    async fn work_in_zworks_folder_needs_no_question_but_planning_changes_nothing() {
        let place = Place::new();
        let (events, answer, _) = send(&place, "[oc:write note.txt]", Ask::default()).await;
        assert_eq!(answer, "The file is saved.");
        assert!(!kinds(&events).contains(&"permission"));
        assert!(place.work.join("note.txt").is_file());

        let (_, answer, _) = send(&place, "[oc:write plan.txt]", Ask { plan: true, say_yes: true, ..Default::default() }).await;
        assert_eq!(answer, "I didn't write it.");
        assert!(!place.work.join("plan.txt").exists());

        let outside = dirs::home_dir().unwrap().join(format!("zwork-test-{}.txt", uuid::Uuid::new_v4().simple()));
        let (events, _, _) = send(&place, &format!("[oc:write {}]", outside.display()), Ask::default()).await;
        assert!(events[at(&events, "permission")]["reason"].as_str().unwrap().starts_with("Save or change files in your"));
        assert!(!outside.exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[allow(clippy::await_holding_lock)]
    async fn stop_ends_the_app_too() {
        let place = Place::new();
        let ask = Ask { stop_at: Some("Working on it"), ..Default::default() };
        let (_, answer, shared) = send(&place, "[oc:hang]", ask).await;
        assert_eq!(answer, "Working on it.");
        assert!(load_links().iter().all(|l| l.chat != shared.chat_id), "a stopped reply is not one to go on from");
        let pid = place.log()[0]["pid"].as_i64().unwrap() as i32;
        let alive = || nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok();
        for _ in 0..50 {
            if !alive() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!alive(), "the program is gone");
        assert_eq!(place.heard("session/cancel"), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[allow(clippy::await_holding_lock)]
    async fn a_failure_is_said_plainly_and_never_sent_twice() {
        let place = Place::new();
        for (text, words) in [("[oc:bad-key]", "It says: 500 Invalid API key"), ("[oc:signed-out]", "isn't signed in"), ("[oc:die]", "closed before it finished")] {
            let before = place.heard("session/prompt");
            let (events, _, _) = send(&place, text, Ask::default()).await;
            let said = events[at(&events, "error")]["text"].as_str().unwrap();
            assert!(said.contains(words), "{said}");
            assert_eq!(place.heard("session/prompt"), before + 1, "{text}");
        }
        let (events, _, _) = send(&place, "hi", Ask { model: "free/gone", ..Default::default() }).await;
        assert!(events[at(&events, "error")]["text"].as_str().unwrap().contains("Pick another model for it"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[allow(clippy::await_holding_lock)]
    async fn the_next_message_goes_on_in_the_same_conversation() {
        let place = Place::new();
        let (_, answer, shared) = send(&place, "hello", Ask { model: "free/careful", ..Default::default() }).await;
        assert_eq!(answer, "OpenCode (free/careful, build) heard: hello.");
        let rows = chatstore::get(&shared.chat_id).unwrap().messages;
        let resume = conversation_for("opencode", &shared.chat_id, &shared.cwd, &rows);
        assert!(resume.is_some());
        assert!(conversation_for("opencode", &shared.chat_id, "/elsewhere", &rows).is_none());
        let (_, answer, _) = send(&place, "again", Ask { resume, plan: true, ..Default::default() }).await;
        assert_eq!(answer, "OpenCode (free/quick, plan) heard: again. I remember this chat.");
        assert_eq!((place.heard("session/new"), place.heard("session/resume")), (1, 1));
        // Another model answered since: the two went apart.
        chatstore::append_message(&shared.chat_id, "assistant", json!("from elsewhere"));
        let rows = chatstore::get(&shared.chat_id).unwrap().messages;
        assert!(conversation_for("opencode", &shared.chat_id, &shared.cwd, &rows).is_none());
    }
}
