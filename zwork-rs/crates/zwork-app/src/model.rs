//! UI-side chat/message model and reducer for sidecar SSE events.
//! Mirrors the shapes in `app/src/lib/api.ts` + `store.ts`.

use std::time::Instant;

use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct ChatSummaryUi {
    pub id: String,
    pub title: String,
    pub updated_at: i64,
    pub created_at: i64,
    pub message_count: usize,
    pub model: String,
    pub project_id: String,
    pub kind: String,
    pub preview: String,
}

impl ChatSummaryUi {
    pub fn from_json(v: &Value) -> Self {
        ChatSummaryUi {
            id: s(v, "id"),
            title: {
                let t = s(v, "title");
                if t.trim().is_empty() { "New chat".into() } else { t }
            },
            updated_at: v.get("updated_at").and_then(Value::as_i64).unwrap_or(0),
            created_at: v.get("created_at").and_then(Value::as_i64).unwrap_or(0),
            message_count: v.get("message_count").and_then(Value::as_u64).unwrap_or(0) as usize,
            model: s(v, "model"),
            project_id: s(v, "project_id"),
            kind: {
                let k = s(v, "kind");
                if k.is_empty() { "chat".into() } else { k }
            },
            preview: s(v, "preview"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    System,
}

impl Role {
    fn from_str(s: &str) -> Self {
        match s {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            _ => Role::System,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct UiTool {
    pub id: String,
    pub name: String,
    pub label: String,
    pub input: Option<Value>,
    pub result: Option<String>,
    pub ok: bool,
    pub done: bool,
    pub card: Option<Value>,
    pub risk: Option<String>,
    pub reason: Option<String>,
    pub pending_gate: Option<String>,
    pub expanded: bool,
}

/// A `create_artifact` call whose arguments are still streaming. Rendered as a
/// live-building canvas card in the chat instead of the generic thinking label;
/// cleared as soon as the finished artifact block (or an error) arrives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtifactBuildDraft {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub language: String,
    pub content: String,
}

#[derive(Clone, Debug)]
pub struct UiMessage {
    pub id: String,
    pub role: Role,
    pub speaker: Option<String>,
    pub text: String,
    pub thinking: String,
    pub tools: Vec<UiTool>,
    /// Live `create_artifact` draft while the tool call's arguments stream.
    pub artifact_build: Option<ArtifactBuildDraft>,
    pub error: Option<String>,
    pub meta: Option<String>,
    pub usage: Option<Value>,
    /// "bad" when the person flagged this reply (shown by the thumbs-down button).
    pub feedback: Option<String>,
    pub created_at: i64,
    pub streaming: bool,
    /// When this reply started streaming locally (for tokens/sec).
    pub stream_started: Option<Instant>,
    /// Completion speed in output tokens per second, set once the reply finishes.
    pub tok_per_sec: Option<f64>,
    /// Thinking block inside the process panel (expanded by default, like the original).
    pub thinking_open: bool,
    /// Assistant process/tools panel expanded (collapsed by default like the original).
    pub tools_open: bool,
    /// The user clicked the process toggle during this stream, so auto open/close stops.
    pub tools_manual: bool,
}

impl Default for UiMessage {
    fn default() -> Self {
        UiMessage {
            id: String::new(),
            role: Role::Assistant,
            speaker: None,
            text: String::new(),
            thinking: String::new(),
            tools: Vec::new(),
            artifact_build: None,
            error: None,
            meta: None,
            usage: None,
            feedback: None,
            created_at: 0,
            streaming: false,
            stream_started: None,
            tok_per_sec: None,
            thinking_open: true,
            tools_open: false,
            tools_manual: false,
        }
    }
}

impl UiMessage {
    /// Computes completion tokens/sec once the stream is finished.
    pub fn finish_timing(&mut self) {
        if self.tok_per_sec.is_some() {
            return;
        }
        let Some(start) = self.stream_started else { return };
        let secs = start.elapsed().as_secs_f64();
        if secs < 0.05 {
            return;
        }
        let tokens = self
            .usage
            .as_ref()
            .and_then(usage_output_tokens)
            .unwrap_or_else(|| {
                // Fallback estimate when the provider sends no usage record: ~4 chars per token.
                let chars = self.text.chars().filter(|c| !c.is_whitespace()).count();
                (chars as f64 / 4.0).round() as u64
            });
        if tokens == 0 {
            return;
        }
        self.tok_per_sec = Some(tokens as f64 / secs);
    }
}

fn usage_output_tokens(u: &Value) -> Option<u64> {
    ["completion_tokens", "output_tokens", "output"]
        .iter()
        .find_map(|k| {
            u.get(*k).and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_i64().map(|n| n.max(0) as u64))
            })
        })
        .filter(|n| *n > 0)
}

impl Default for Role {
    fn default() -> Self {
        Role::Assistant
    }
}

#[derive(Clone, Debug, Default)]
pub struct PendingQuestion {
    pub id: Option<String>,
    pub question: String,
    pub options: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PendingGate {
    pub gate_id: String,
    pub tool: String,
    pub risk: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct TodoItem {
    pub content: String,
    pub status: String,
}

#[derive(Clone, Debug)]
pub struct UiChat {
    /// Current key in the UI map (may be `tmp_*` until the server names the chat).
    pub id: String,
    pub server_id: Option<String>,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub model: String,
    pub project_id: String,
    pub messages: Vec<UiMessage>,
    pub loaded: bool,
    pub loading: bool,
    pub streaming: bool,
    pub status: Option<String>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub pending_question: Option<PendingQuestion>,
    pub pending_gate: Option<PendingGate>,
    pub todos: Vec<TodoItem>,
    pub queued: Vec<Value>,
    pub last_user_message: Option<String>,
}

impl UiChat {
    pub fn new_temp(id: String, title: String, model: String) -> Self {
        let now = chrono::Utc::now().timestamp_millis();
        UiChat {
            id,
            server_id: None,
            title,
            created_at: now,
            updated_at: now,
            model,
            project_id: String::new(),
            messages: Vec::new(),
            loaded: true,
            loading: false,
            streaming: false,
            status: None,
            error: None,
            notice: None,
            pending_question: None,
            pending_gate: None,
            todos: Vec::new(),
            queued: Vec::new(),
            last_user_message: None,
        }
    }

    pub fn from_json(v: &Value) -> Self {
        let id = s(v, "id");
        let messages = v
            .get("messages")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().map(parse_message).collect())
            .unwrap_or_default();
        UiChat {
            server_id: (!id.is_empty() && !id.starts_with("tmp_")).then(|| id.clone()),
            id,
            title: {
                let t = s(v, "title");
                if t.trim().is_empty() { "New chat".into() } else { t }
            },
            created_at: v.get("created_at").and_then(Value::as_i64).unwrap_or(0),
            updated_at: v.get("updated_at").and_then(Value::as_i64).unwrap_or(0),
            model: s(v, "model"),
            project_id: s(v, "project_id"),
            messages,
            loaded: true,
            loading: false,
            streaming: v.get("running").and_then(Value::as_bool).unwrap_or(false),
            status: None,
            error: None,
            notice: None,
            pending_question: None,
            pending_gate: None,
            todos: Vec::new(),
            queued: Vec::new(),
            last_user_message: None,
        }
    }

    pub fn push_user_message(&mut self, text: &str) {
        let list = split_attachments(text);
        for (i, part) in list.into_iter().enumerate() {
            self.messages.push(UiMessage {
                id: format!("local_user_{}_{i}", self.messages.len()),
                role: Role::User,
                text: part,
                created_at: chrono::Utc::now().timestamp_millis(),
                ..Default::default()
            });
        }
        self.last_user_message = Some(text.to_string());
        self.error = None;
        self.notice = None;
    }

    pub fn push_assistant_placeholder(&mut self) {
        self.messages.push(UiMessage {
            id: format!("local_assistant_{}", self.messages.len()),
            role: Role::Assistant,
            streaming: true,
            stream_started: Some(Instant::now()),
            created_at: chrono::Utc::now().timestamp_millis(),
            ..Default::default()
        });
        self.streaming = true;
    }

    fn ensure_assistant(&mut self) -> &mut UiMessage {
        let needs_new = match self.messages.last() {
            Some(m) => m.role != Role::Assistant || !m.streaming,
            None => true,
        };
        if needs_new {
            self.push_assistant_placeholder();
        }
        self.messages.last_mut().expect("assistant message")
    }

    pub fn last_assistant(&self) -> Option<&UiMessage> {
        self.messages.iter().rev().find(|m| m.role == Role::Assistant)
    }

    /// Applies one SSE `StreamEvent` (raw JSON) to the chat.
    pub fn apply_event(&mut self, ev: &Value) {
        let ty = ev.get("type").and_then(Value::as_str).unwrap_or("");
        match ty {
            "delta" => {
                let text = s(ev, "text");
                let msg = self.ensure_assistant();
                msg.text.push_str(&text);
                // The finished artifact block replaces the live-building draft.
                if msg.artifact_build.is_some() && text.contains("[[/DOCUMENT]]") {
                    msg.artifact_build = None;
                }
            }
            "artifact_build" => {
                let new_id = s(ev, "id");
                let msg = self.ensure_assistant();
                let reset = ev.get("reset").and_then(Value::as_bool).unwrap_or(false)
                    || msg.artifact_build.as_ref().is_none_or(|b| b.id != new_id);
                if reset {
                    msg.artifact_build = Some(ArtifactBuildDraft {
                        id: new_id.clone(),
                        ..Default::default()
                    });
                }
                let draft = msg.artifact_build.get_or_insert_with(ArtifactBuildDraft::default);
                let kind = s(ev, "kind");
                if !kind.is_empty() {
                    draft.kind = kind;
                }
                let title = s(ev, "title");
                if !title.is_empty() {
                    draft.title = title;
                }
                let language = s(ev, "language");
                if !language.is_empty() {
                    draft.language = language;
                }
                let delta = s(ev, "delta");
                if reset {
                    draft.content = delta;
                } else {
                    draft.content.push_str(&delta);
                }
                self.status = None;
            }
            "thinking_delta" => {
                let text = s(ev, "text");
                let msg = self.ensure_assistant();
                msg.thinking.push_str(&text);
            }
            "thinking_end" => {}
            "status" => {
                self.status = Some(s(ev, "text"));
            }
            "meta" => {
                let msg = self.ensure_assistant();
                let provider = s(ev, "upstream_provider");
                let resolved = s(ev, "resolved_model");
                let model = s(ev, "model");
                let label = [provider, resolved, model].into_iter().find(|x| !x.is_empty());
                if let Some(l) = label {
                    msg.meta = Some(l);
                }
            }
            "backup_model" | "spend_warning" | "spend_limit" => {
                let text = s(ev, "text");
                if !text.is_empty() {
                    self.notice = Some(text);
                }
                if ty == "spend_limit" {
                    self.error = Some(self.notice.clone().unwrap_or_default());
                }
            }
            "tool_use" | "tool_start" => {
                let name = if ty == "tool_use" { s(ev, "name") } else { s(ev, "tool") };
                let id = if ty == "tool_use" { s(ev, "id") } else { format!("tool_{}", self.messages.len()) };
                let msg = self.ensure_assistant();
                msg.tools.push(UiTool {
                    id,
                    label: tool_step_label(&name, false),
                    name,
                    input: ev.get("input").cloned().filter(|v| !v.is_null()),
                    ok: true,
                    done: false,
                    ..Default::default()
                });
            }
            "tool_progress" | "activity" => {
                let id = s(ev, "id");
                let tool_id = s(ev, "tool_id");
                let label = s(ev, "label");
                let done = ev.get("done").and_then(Value::as_bool);
                let msg = self.ensure_assistant();
                let pos = msg
                    .tools
                    .iter()
                    .rposition(|t| (!id.is_empty() && t.id == id) || (!tool_id.is_empty() && t.id == tool_id))
                    .or_else(|| msg.tools.len().checked_sub(1));
                if let Some(i) = pos {
                    let t = &mut msg.tools[i];
                    if !label.is_empty() {
                        t.label = label;
                    }
                    if let Some(d) = done {
                        t.done = d;
                    }
                } else {
                    msg.tools.push(UiTool {
                        id: if id.is_empty() { format!("act_{}", msg.tools.len()) } else { id },
                        name: s(ev, "label"),
                        label: s(ev, "label"),
                        done: done.unwrap_or(true),
                        ok: true,
                        ..Default::default()
                    });
                }
            }
            "tool_result" | "tool_complete" => {
                let ok = ev.get("ok").and_then(Value::as_bool).unwrap_or(true);
                let message = s(ev, "message");
                let id = {
                    let a = s(ev, "tool_use_id");
                    if a.is_empty() { s(ev, "id") } else { a }
                };
                let name = if ty == "tool_result" { s(ev, "tool") } else { s(ev, "tool") };
                let msg = self.ensure_assistant();
                if name == "create_artifact" {
                    msg.artifact_build = None;
                }
                if let Some(tool) = find_tool_mut(msg, &id, &name) {
                    tool.done = true;
                    tool.ok = ok;
                    tool.label = tool_step_label(&tool.name, true);
                    if !message.is_empty() {
                        tool.result = Some(message);
                    }
                } else {
                    msg.tools.push(UiTool {
                        id: if id.is_empty() { format!("tool_{}", msg.tools.len()) } else { id },
                        label: tool_step_label(&name, true),
                        name: name.clone(),
                        result: Some(message),
                        ok,
                        done: true,
                        ..Default::default()
                    });
                }
            }
            "permission" => {
                let blocked = ev.get("blocked").and_then(Value::as_bool).unwrap_or(false);
                let tool = s(ev, "tool");
                let risk = s(ev, "risk");
                let reason = s(ev, "reason");
                let gate_id = s(ev, "gate_id");
                let tool_use_id = s(ev, "tool_use_id");
                let msg = self.ensure_assistant();
                if let Some(t) = find_tool_mut(msg, &tool_use_id, &tool) {
                    t.risk = Some(risk.clone());
                    t.reason = Some(reason.clone());
                    if !blocked && !gate_id.is_empty() {
                        t.pending_gate = Some(gate_id.clone());
                    }
                }
                if blocked {
                    self.error = Some(format!("{reason}"));
                } else if !gate_id.is_empty() {
                    self.pending_gate = Some(PendingGate { gate_id, tool, risk, reason });
                }
            }
            "permission_recovery" => {
                self.notice = Some(s(ev, "message"));
            }
            "ask_question" => {
                let options = ev
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default();
                let id = {
                    let q = s(ev, "question_id");
                    if q.is_empty() { None } else { Some(q) }
                };
                self.pending_question = Some(PendingQuestion { id, question: s(ev, "question"), options });
            }
            "card" => {
                let tool_use_id = s(ev, "tool_use_id");
                if let Some(card) = ev.get("card") {
                    let msg = self.ensure_assistant();
                    let pos = msg
                        .tools
                        .iter()
                        .rposition(|t| !tool_use_id.is_empty() && t.id == tool_use_id)
                        .or_else(|| msg.tools.len().checked_sub(1));
                    if let Some(i) = pos {
                        msg.tools[i].card = Some(card.clone());
                    }
                }
            }
            "todo_update" => {
                self.todos = ev
                    .get("todos")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|t| TodoItem { content: s(t, "content"), status: s(t, "status") })
                            .filter(|t| !t.content.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "usage" => {
                let msg = self.ensure_assistant();
                msg.usage = Some(ev.clone());
            }
            "compaction" => {
                if s(ev, "status") == "complete" {
                    self.status = None;
                } else {
                    self.notice = Some(format!("Compaction failed: {}", s(ev, "error")));
                }
            }
            "queue" => {
                self.queued = ev.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            }
            "queued" => {}
            "user_message" => {
                // A queued message rotated in: show it as a user bubble.
                let text = s(ev, "text");
                if !text.is_empty() {
                    // Drop the empty streaming assistant before the queued user turn.
                    self.push_user_message(&text);
                    self.push_assistant_placeholder();
                }
            }
            "message_ids" => {
                // Swap temp ids for server ids where possible.
                if let (Some(uid), Some(msg)) = (ev.get("user").and_then(Value::as_str), self.messages.iter_mut().rev().find(|m| m.role == Role::User)) {
                    if !uid.is_empty() {
                        msg.id = uid.to_string();
                    }
                }
                if let Some(aid) = ev.get("assistant").and_then(Value::as_str) {
                    if let Some(msg) = self.messages.last_mut() {
                        if msg.role == Role::Assistant && !aid.is_empty() {
                            msg.id = aid.to_string();
                        }
                    }
                }
            }
            "error" => {
                let text = s(ev, "text");
                self.error = Some(if text.is_empty() { "Something went wrong.".into() } else { text.clone() });
                self.streaming = false;
                self.status = None;
                if let Some(msg) = self.messages.last_mut() {
                    if msg.role == Role::Assistant {
                        msg.error = Some(text);
                        msg.streaming = false;
                        msg.artifact_build = None;
                    }
                }
            }
            "needs_setup" => {
                self.error = Some("Add a model in Settings first: paste an API key or connect zWork Router.".into());
                self.streaming = false;
                self.status = None;
                if let Some(msg) = self.messages.last_mut() {
                    msg.streaming = false;
                }
            }
            "done" | "end" => {
                self.streaming = false;
                self.status = None;
                if let Some(msg) = self.messages.last_mut() {
                    if msg.role == Role::Assistant {
                        msg.streaming = false;
                        msg.artifact_build = None;
                        msg.finish_timing();
                    }
                }
                self.purge_empty_assistant();
            }
            "heartbeat" | "run_state" | "chat" => {}
            _ => {}
        }
    }

    fn purge_empty_assistant(&mut self) {
        if let Some(last) = self.messages.last() {
            let empty = last.role == Role::Assistant
                && last.text.trim().is_empty()
                && last.thinking.trim().is_empty()
                && last.tools.is_empty()
                && last.artifact_build.is_none()
                && last.error.is_none();
            if empty && self.error.is_none() {
                self.messages.pop();
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Text for display bubbles. `attachments` markers split user turns.
    pub fn display_title(&self) -> String {
        if self.title.trim().is_empty() { "New chat".into() } else { self.title.clone() }
    }
}

fn split_attachments(text: &str) -> Vec<String> {
    // The composer joins attached files as trailing `[Attached: name]` lines.
    // Keep them inside the same bubble text for simplicity.
    vec![text.to_string()]
}

/// Friendly process-panel label for tool calls. The native `create_artifact`
/// call reads as a plain-language step instead of a raw snake_case tool name.
fn tool_step_label(name: &str, done: bool) -> String {
    match name {
        "create_artifact" => if done { "Created artifact" } else { "Creating artifact" }.to_string(),
        "show_card" => if done { "Showed a card" } else { "Showing a card" }.to_string(),
        _ => name.to_string(),
    }
}

fn find_tool_mut<'a>(msg: &'a mut UiMessage, id: &str, name: &str) -> Option<&'a mut UiTool> {
    if !id.is_empty() {
        if let Some(pos) = msg.tools.iter().rposition(|t| t.id == id && !t.done) {
            return msg.tools.get_mut(pos);
        }
        if let Some(pos) = msg.tools.iter().rposition(|t| t.id == id) {
            return msg.tools.get_mut(pos);
        }
    }
    if !name.is_empty() {
        if let Some(pos) = msg.tools.iter().rposition(|t| t.name == name && !t.done) {
            return msg.tools.get_mut(pos);
        }
        if let Some(pos) = msg.tools.iter().rposition(|t| t.name == name) {
            return msg.tools.get_mut(pos);
        }
    }
    msg.tools.iter_mut().rev().find(|t| !t.done)
}

pub fn parse_message(v: &Value) -> UiMessage {
    let mut msg = UiMessage {
        id: s(v, "id"),
        role: Role::from_str(&s(v, "role")),
        speaker: v.get("speaker").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
        created_at: v.get("created_at").and_then(Value::as_i64).unwrap_or(0),
        usage: v.get("usage").cloned().filter(|u| !u.is_null()),
        feedback: v
            .get("feedback")
            .and_then(Value::as_str)
            .filter(|f| !f.is_empty())
            .map(str::to_string),
        ..Default::default()
    };
    if let Some(content) = v.get("content") {
        match content {
            Value::String(text) => msg.text = text.clone(),
            Value::Array(blocks) => {
                for block in blocks {
                    let ty = block.get("type").and_then(Value::as_str).unwrap_or("");
                    match ty {
                        "text" => {
                            if let Some(t) = block.get("text").and_then(Value::as_str) {
                                if !msg.text.is_empty() && !msg.text.ends_with('\n') {
                                    msg.text.push('\n');
                                }
                                msg.text.push_str(t);
                            }
                        }
                        "thinking" => {
                            if let Some(t) = block.get("thinking").and_then(Value::as_str).or_else(|| block.get("text").and_then(Value::as_str)) {
                                msg.thinking.push_str(t);
                            }
                        }
                        "tool_use" => {
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
                            msg.tools.push(UiTool {
                                id: block.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                                label: name.clone(),
                                name,
                                input: block.get("input").cloned(),
                                ok: true,
                                done: false,
                                ..Default::default()
                            });
                        }
                        "tool_result" => {
                            let id = block.get("tool_use_id").and_then(Value::as_str).unwrap_or("");
                            let is_error = block.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                            let out = json_to_text(block.get("content"));
                            let pos = msg
                                .tools
                                .iter()
                                .rposition(|t| !id.is_empty() && t.id == id)
                                .or_else(|| msg.tools.len().checked_sub(1));
                            if let Some(i) = pos {
                                let t = &mut msg.tools[i];
                                t.result = Some(out);
                                t.ok = !is_error;
                                t.done = true;
                            }
                        }
                        "image" => {}
                        _ => {
                            if let Some(t) = block.get("text").and_then(Value::as_str) {
                                msg.text.push_str(t);
                            }
                        }
                    }
                }
            }
            Value::Object(_) => {
                if let Some(t) = content.get("text").and_then(Value::as_str) {
                    msg.text = t.to_string();
                }
            }
            _ => {}
        }
    }
    if let Some(activities) = v.get("activities").and_then(Value::as_array) {
        for act in activities {
            let label = act.get("label").and_then(Value::as_str).unwrap_or("").to_string();
            if label.is_empty() {
                continue;
            }
            if msg.tools.iter().any(|t| t.label == label) {
                continue;
            }
            msg.tools.push(UiTool {
                id: act.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                name: label.clone(),
                label,
                done: act.get("done").and_then(Value::as_bool).unwrap_or(true),
                ok: true,
                ..Default::default()
            });
        }
    }
    if let Some(err) = v.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
        msg.error = Some(err.to_string());
    }
    msg
}

fn json_to_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str).or_else(|| b.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

pub fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn applies_streaming_deltas_and_tools() {
        let mut chat = UiChat::new_temp("tmp_1".into(), "Test".into(), "m".into());
        chat.push_user_message("hi");
        chat.push_assistant_placeholder();
        chat.apply_event(&json!({"type":"delta","text":"Hel"}));
        chat.apply_event(&json!({"type":"delta","text":"lo"}));
        chat.apply_event(&json!({"type":"thinking_delta","text":"hmm"}));
        chat.apply_event(&json!({"type":"tool_use","id":"t1","name":"read_file","input":{"path":"a.txt"}}));
        chat.apply_event(&json!({"type":"tool_result","tool":"read_file","ok":true,"message":"contents","tool_use_id":"t1"}));
        chat.apply_event(&json!({"type":"done"}));
        let a = chat.last_assistant().unwrap();
        assert_eq!(a.text, "Hello");
        assert_eq!(a.thinking, "hmm");
        assert_eq!(a.tools.len(), 1);
        assert!(a.tools[0].done && a.tools[0].ok);
        assert!(!a.streaming);
    }

    #[test]
    fn tracks_live_artifact_build_and_clears_on_finish() {
        let mut chat = UiChat::new_temp("tmp_2".into(), "Test".into(), "m".into());
        chat.push_user_message("make it");
        chat.push_assistant_placeholder();
        chat.apply_event(&json!({"type":"artifact_build","id":"a1","kind":"preview","title":"Timer","language":"","delta":"<!DOCTYPE html>","reset":true}));
        chat.apply_event(&json!({"type":"artifact_build","id":"a1","kind":"preview","title":"Timer","language":"","delta":"<html>","reset":false}));
        {
            let msg = chat.last_assistant().unwrap();
            let draft = msg.artifact_build.as_ref().unwrap();
            assert_eq!(draft.title, "Timer");
            assert_eq!(draft.kind, "preview");
            assert_eq!(draft.content, "<!DOCTYPE html><html>");
        }
        // A new tool call id starts a fresh draft.
        chat.apply_event(&json!({"type":"artifact_build","id":"a2","kind":"doc","title":"Notes","delta":"# Hi","reset":true}));
        {
            let msg = chat.last_assistant().unwrap();
            let draft = msg.artifact_build.as_ref().unwrap();
            assert_eq!(draft.id, "a2");
            assert_eq!(draft.content, "# Hi");
        }
        // The finished canonical block replaces the live draft.
        chat.apply_event(&json!({"type":"delta","text":"[[DOCUMENT kind=\"doc\" title=\"Notes\"]]\n# Hi\n[[/DOCUMENT]]"}));
        assert!(chat.last_assistant().unwrap().artifact_build.is_none());
        // A tool result clears a lingering draft (e.g. a rejected build).
        chat.apply_event(&json!({"type":"artifact_build","id":"a3","kind":"code","title":"x","delta":"fn","reset":true}));
        chat.apply_event(&json!({"type":"tool_result","tool":"create_artifact","ok":false,"message":"bad","tool_use_id":"a3"}));
        assert!(chat.last_assistant().unwrap().artifact_build.is_none());
    }

    #[test]
    fn parses_saved_blocks() {
        let msg = parse_message(&json!({
            "id":"m1","role":"assistant","content":[
                {"type":"thinking","thinking":"plan"},
                {"type":"text","text":"Answer"},
                {"type":"tool_use","id":"u1","name":"bash","input":{"cmd":"ls"}},
                {"type":"tool_result","tool_use_id":"u1","content":"file.txt"}
            ]
        }));
        assert_eq!(msg.text, "Answer");
        assert_eq!(msg.thinking, "plan");
        assert_eq!(msg.tools.len(), 1);
        assert_eq!(msg.tools[0].result.as_deref(), Some("file.txt"));
    }
}
