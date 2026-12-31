//! UI-side chat/message model and reducer for sidecar SSE events.
//! Mirrors the shapes in `app/src/lib/api.ts` + `store.ts`.

use std::time::Instant;

use serde_json::Value;

use crate::plain::step_label;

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
    /// The crew the chat belongs to ("finance" puts Finance in the sidebar).
    pub crew_id: String,
    /// A group chat's members, and whoever wrote last ("" is the person at this computer).
    pub crew_ids: Vec<String>,
    pub last_speaker: Option<String>,
    pub last_preview: String,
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
            crew_id: s(v, "crew_id"),
            crew_ids: v.get("crew_ids").and_then(Value::as_array).into_iter().flatten().filter_map(|c| c.as_str().map(str::to_string)).collect(),
            last_speaker: v.get("last_speaker").and_then(Value::as_str).map(str::to_string),
            last_preview: s(v, "last_preview"),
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

/// One sub-agent spawned by `spawn_agent` inside a reply. Fed by the
/// `subagent_started` / `subagent_activity` / `subagent_delta` / `subagent_done`
/// stream events.
#[derive(Clone, Debug, Default)]
pub struct UiSubagent {
    pub id: String,
    /// Short display name ("Pricing research").
    pub title: String,
    /// The full brief the sub-agent was given.
    pub description: String,
    pub model: String,
    /// Empty for a top-level sub-agent; otherwise the parent sub-agent's id.
    pub parent_id: String,
    pub depth: u32,
    /// "running" | "done" | "error"
    pub status: String,
    /// Streamed output so far (or the final result).
    pub output: String,
    pub error: Option<String>,
    /// Latest tool step ("Searching the web for …"), empty while thinking/writing.
    pub activity: String,
    /// The `spawn_agent` tool call that started it.
    pub tool_use_id: String,
    pub turns: Option<u64>,
    pub duration_ms: Option<u64>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// Whether the output panel is open (open while running, collapsed on finish).
    pub expanded: bool,
}

impl UiSubagent {
    pub fn is_running(&self) -> bool {
        self.status == "running"
    }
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

/// One file attached to a chat message (or waiting in the composer).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiAttachment {
    /// Composer-only client id; empty for attachments loaded from history.
    pub id: String,
    pub name: String,
    pub mime: String,
    /// "image" | "file"
    pub kind: String,
    pub size: u64,
    /// Local path on disk (the original file the person picked or dropped).
    pub path: String,
}

impl UiAttachment {
    pub fn from_value(v: &Value) -> Option<Self> {
        let name = v.get("name").and_then(Value::as_str)?.trim();
        if name.is_empty() {
            return None;
        }
        let mime = v.get("mime").and_then(Value::as_str).unwrap_or("").to_string();
        let kind = v
            .get("kind")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| if mime.starts_with("image/") { "image".into() } else { "file".into() });
        Some(UiAttachment {
            id: v.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            name: name.to_string(),
            mime,
            kind,
            size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
            path: v.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
        })
    }
}

/// Compact human size for a file chip ("12 KB", "1.4 MB").
pub fn attachment_size_label(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", ((bytes as f64) / 1024.0).round() as u64)
    } else {
        format!("{:.1} MB", (bytes as f64) / (1024.0 * 1024.0))
    }
}

#[derive(Clone, Debug)]
pub struct UiMessage {
    pub id: String,
    pub role: Role,
    pub speaker: Option<String>,
    pub text: String,
    /// Files the person attached when sending this message.
    pub attachments: Vec<UiAttachment>,
    pub thinking: String,
    pub tools: Vec<UiTool>,
    /// Sub-agents spawned during this reply (live; not persisted across reloads).
    pub subagents: Vec<UiSubagent>,
    /// Live `create_artifact` draft while the tool call's arguments stream.
    pub artifact_build: Option<ArtifactBuildDraft>,
    pub error: Option<String>,
    pub meta: Option<String>,
    pub usage: Option<Value>,
    /// "bad" when the person flagged this reply (shown by the thumbs-down button).
    pub feedback: Option<String>,
    pub created_at: i64,
    pub streaming: bool,
    /// When this reply started streaming locally (for its elapsed time).
    pub stream_started: Option<Instant>,
    /// When the last piece of this reply arrived.
    pub last_progress: Option<Instant>,
    /// Thinking block inside the process panel (expanded by default, like the original).
    pub thinking_open: bool,
    /// Assistant process/tools panel expanded (collapsed by default like the original).
    pub tools_open: bool,
    /// The user clicked the process toggle during this stream, so auto open/close stops.
    pub tools_manual: bool,
}

impl UiMessage {
    /// Seconds without anything new, while no step of the reply is running that
    /// shows its own progress.
    pub fn quiet_secs(&self) -> u64 {
        let busy = self.artifact_build.is_some() || self.tools.iter().any(|t| !t.done) || self.subagents.iter().any(UiSubagent::is_running);
        if !self.streaming || busy {
            return 0;
        }
        self.last_progress.map_or(0, |t| t.elapsed().as_secs())
    }
}

/// What to say under a reply that has stopped moving for `secs` seconds.
pub fn quiet_line(secs: u64) -> Option<String> {
    match secs {
        0..=4 => None,
        5..=44 => Some("Still working…".to_string()),
        _ => Some("Waiting for the AI service. If it stays quiet, zWork tries again by itself.".to_string()),
    }
}

impl Default for UiMessage {
    fn default() -> Self {
        UiMessage {
            id: String::new(),
            role: Role::Assistant,
            speaker: None,
            text: String::new(),
            attachments: Vec::new(),
            thinking: String::new(),
            tools: Vec::new(),
            subagents: Vec::new(),
            artifact_build: None,
            error: None,
            meta: None,
            usage: None,
            feedback: None,
            created_at: 0,
            streaming: false,
            stream_started: None,
            last_progress: None,
            thinking_open: true,
            tools_open: false,
            tools_manual: false,
        }
    }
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
    pub tool_use_id: String,
    /// What the step was called with. The step itself may be gone from the chat after a reload.
    pub input: Option<Value>,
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
    /// The spend limit stopped this send: the card says why, with a way to raise it.
    pub limit: Option<String>,
    /// No model is set up yet (the backend's reason): the chat offers Open Settings and Retry.
    pub needs_setup: Option<String>,
    pub pending_question: Option<PendingQuestion>,
    /// Steps waiting for Allow / Don't allow, oldest first. The first one is on screen.
    pub pending_gates: Vec<PendingGate>,
    pub todos: Vec<TodoItem>,
    pub queued: Vec<Value>,
    pub last_user_message: Option<String>,
    /// What the last send really was: the typed text and the uploaded files, so Retry can send the same thing.
    pub last_send: Option<(String, Vec<crate::attach::Attachment>)>,
    /// A crew group chat's members (empty for other chats).
    pub crew_ids: Vec<String>,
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
            limit: None,
            needs_setup: None,
            pending_question: None,
            pending_gates: Vec::new(),
            todos: Vec::new(),
            queued: Vec::new(),
            last_user_message: None,
            last_send: None,
            crew_ids: Vec::new(),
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
            limit: None,
            needs_setup: None,
            pending_question: None,
            pending_gates: v
                .get("gates")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(PendingGate::from_json).collect())
                .unwrap_or_default(),
            todos: Vec::new(),
            queued: Vec::new(),
            last_user_message: None,
            last_send: None,
            crew_ids: str_list(v, "crew_ids"),
        }
    }

    pub fn push_user_message(&mut self, text: &str) {
        self.push_user_message_with_attachments(text, &[]);
    }

    pub fn push_user_message_with_attachments(&mut self, text: &str, attachments: &[UiAttachment]) {
        let list = split_attachments(text);
        for (i, part) in list.into_iter().enumerate() {
            self.messages.push(UiMessage {
                id: format!("local_user_{}_{i}", self.messages.len()),
                role: Role::User,
                text: part,
                attachments: if i == 0 { attachments.to_vec() } else { Vec::new() },
                created_at: chrono::Utc::now().timestamp_millis(),
                ..Default::default()
            });
        }
        self.last_user_message = Some(text.to_string());
        self.error = None;
        self.limit = None;
        self.needs_setup = None;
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

    /// How many user messages come before `idx` (0-based position of the user
    /// message among user messages; the backend uses it to find the stored row).
    pub fn user_index_at(&self, idx: usize) -> usize {
        self.messages.iter().take(idx).filter(|m| m.role == Role::User).count()
    }

    /// Drops message `idx` and everything after it (edit). Returns false when
    /// `idx` is not a user message, so nothing is cut.
    pub fn cut_from_user(&mut self, idx: usize) -> bool {
        if self.messages.get(idx).map(|m| m.role) != Some(Role::User) {
            return false;
        }
        self.messages.truncate(idx);
        self.error = None;
        self.limit = None;
        self.needs_setup = None;
        true
    }

    /// Regenerate: finds the user message right before reply `idx`, drops the
    /// reply and everything after it, and returns that user message's
    /// (index, stored id, text).
    pub fn cut_reply(&mut self, idx: usize) -> Option<(usize, String, String)> {
        if self.messages.get(idx).map(|m| m.role) != Some(Role::Assistant) {
            return None;
        }
        let u = self.messages[..idx].iter().rposition(|m| m.role == Role::User)?;
        let (id, text) = (self.messages[u].id.clone(), self.messages[u].text.clone());
        self.messages.truncate(idx);
        self.error = None;
        self.limit = None;
        self.needs_setup = None;
        Some((u, id, text))
    }

    pub fn last_assistant(&self) -> Option<&UiMessage> {
        self.messages.iter().rev().find(|m| m.role == Role::Assistant)
    }

    /// Applies one SSE `StreamEvent` (raw JSON) to the chat.
    pub fn apply_event(&mut self, ev: &Value) {
        let ty = ev.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(ty, "delta" | "thinking_delta" | "artifact_build" | "tool_use" | "tool_start" | "tool_result" | "tool_progress" | "activity") {
            if let Some(msg) = self.messages.last_mut().filter(|m| m.streaming) {
                msg.last_progress = Some(Instant::now());
            }
        }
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
            // The AI service broke off and is asked again: its half answer goes.
            "retry" => {
                let half = s(ev, "text");
                let msg = self.ensure_assistant();
                if let Some(kept) = msg.text.strip_suffix(half.as_str()).map(str::len) {
                    msg.text.truncate(kept);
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
            "spend_limit" => {
                // Nothing ran: drop the empty reply and say why, with a way to raise the limit.
                if self.messages.last().is_some_and(|m| m.role == Role::Assistant && m.text.is_empty() && m.tools.is_empty()) {
                    self.messages.pop();
                }
                let text = s(ev, "text");
                self.limit = Some(if text.is_empty() { "You've reached your spend limit.".into() } else { text });
                self.streaming = false;
                self.status = None;
            }
            "backup_model" | "notice" | "spend_warning" => {
                let text = s(ev, "text");
                if !text.is_empty() {
                    self.notice = Some(text);
                }
            }
            "tool_use" | "tool_start" => {
                let name = if ty == "tool_use" { s(ev, "name") } else { s(ev, "tool") };
                let id = if ty == "tool_use" { s(ev, "id") } else { format!("tool_{}", self.messages.len()) };
                // The question about a step can arrive just before the step itself.
                let gate = self.pending_gates.iter().find(|g| !g.tool_use_id.is_empty() && g.tool_use_id == id);
                let pending_gate = gate.map(|g| g.gate_id.clone());
                let msg = self.ensure_assistant();
                msg.tools.push(UiTool {
                    id,
                    pending_gate,
                    label: step_label(&name, false),
                    name,
                    input: ev.get("input").cloned().filter(|v| !v.is_null()),
                    ok: true,
                    done: false,
                    ..Default::default()
                });
            }
            "tool_progress" | "activity" => {
                let id = s(ev, "id");
                let tool_id = Some(s(ev, "tool_use_id")).filter(|id| !id.is_empty()).unwrap_or_else(|| s(ev, "tool_id"));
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
                    tool.pending_gate = None;
                    tool.done = true;
                    tool.ok = ok;
                    // Still our own words: the backend sends better ones for a step that ran.
                    let running = step_label(&tool.name, false);
                    if tool.label == running {
                        tool.label = if ok { step_label(&tool.name, true) } else { format!("{running} (not done)") };
                    }
                    if !message.is_empty() {
                        tool.result = Some(message);
                    }
                } else {
                    msg.tools.push(UiTool {
                        id: if id.is_empty() { format!("tool_{}", msg.tools.len()) } else { id.clone() },
                        label: step_label(&name, true),
                        name: name.clone(),
                        result: Some(message),
                        ok,
                        done: true,
                        ..Default::default()
                    });
                }
                // The step is over (allowed, refused or timed out): its prompt goes.
                self.pending_gates.retain(|g| id.is_empty() || g.tool_use_id != id);
                if name.starts_with("ask_") {
                    self.pending_question = None;
                }
            }
            "permission" => {
                // `blocked` means "this step waits"; with a gate id the user decides.
                let gate = PendingGate::from_json(ev);
                let msg = self.ensure_assistant();
                if let Some(t) = find_tool_mut(msg, &gate.tool_use_id, &gate.tool) {
                    t.risk = Some(gate.risk.clone());
                    t.reason = Some(gate.reason.clone());
                    t.pending_gate = (!gate.gate_id.is_empty()).then(|| gate.gate_id.clone());
                }
                if !gate.gate_id.is_empty() {
                    self.pending_gates.retain(|g| g.gate_id != gate.gate_id);
                    self.pending_gates.push(gate);
                } else if ev.get("blocked").and_then(Value::as_bool) == Some(true) {
                    self.error = Some(gate.reason);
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
                    if let Some(last) = self.messages.last_mut().filter(|m| m.role == Role::Assistant) {
                        last.streaming = false;
                    }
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
            // ── Sub-agents (spawn_agent) ──────────────────────────────────
            "subagent_started" => {
                let id = s(ev, "task_id");
                if !id.is_empty() {
                    let description = s(ev, "description");
                    let raw_title = s(ev, "title");
                    let title = if !raw_title.is_empty() {
                        raw_title
                    } else {
                        let t: String = description.trim().chars().take(44).collect();
                        if t.is_empty() { "Sub-agent".into() } else { t }
                    };
                    let model = s(ev, "model");
                    let parent_id = s(ev, "parent_task_id");
                    let depth = ev.get("depth").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let tool_use_id = s(ev, "tool_use_id");
                    let msg = self.ensure_assistant();
                    if let Some(existing) = msg.subagents.iter_mut().find(|a| a.id == id) {
                        existing.title = title;
                        existing.description = description;
                        existing.model = model;
                        existing.parent_id = parent_id;
                        existing.depth = depth;
                        existing.tool_use_id = tool_use_id;
                    } else {
                        msg.subagents.push(UiSubagent {
                            id,
                            title,
                            description,
                            model,
                            parent_id,
                            depth,
                            status: "running".into(),
                            tool_use_id,
                            started_at: chrono::Utc::now().timestamp_millis(),
                            expanded: true,
                            ..Default::default()
                        });
                    }
                }
            }
            "subagent_activity" => {
                let id = s(ev, "task_id");
                let label = s(ev, "label");
                if let Some(msg) = self.messages.last_mut() {
                    if let Some(sub) = msg.subagents.iter_mut().rev().find(|a| a.id == id) {
                        sub.activity = label;
                    }
                }
            }
            "subagent_delta" => {
                let id = s(ev, "task_id");
                let text = s(ev, "text");
                if let Some(msg) = self.messages.last_mut() {
                    if let Some(sub) = msg.subagents.iter_mut().rev().find(|a| a.id == id) {
                        sub.output.push_str(&text);
                    }
                }
            }
            "subagent_done" => {
                let id = s(ev, "task_id");
                let result = s(ev, "result");
                let err = ev
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .filter(|e| !e.is_empty())
                    .or_else(|| ev.get("error").filter(|v| !v.is_null() && !v.is_string()).map(|_| "Sub-agent failed".to_string()));
                let model = s(ev, "model");
                let turns = ev.get("turns").and_then(Value::as_u64);
                let duration_ms = ev.get("duration_ms").and_then(Value::as_u64);
                if let Some(msg) = self.messages.last_mut() {
                    if let Some(sub) = msg.subagents.iter_mut().rev().find(|a| a.id == id) {
                        sub.activity.clear();
                        sub.finished_at = Some(chrono::Utc::now().timestamp_millis());
                        if !model.is_empty() {
                            sub.model = model;
                        }
                        if turns.is_some() {
                            sub.turns = turns;
                        }
                        if duration_ms.is_some() {
                            sub.duration_ms = duration_ms;
                        }
                        if let Some(e) = err {
                            sub.status = "error".into();
                            sub.error = Some(e);
                        } else {
                            sub.status = "done".into();
                            if !result.is_empty() {
                                sub.output = result;
                            }
                        }
                        // Running logs are open; completed ones fold to a summary.
                        sub.expanded = false;
                    }
                }
            }
            // ── Mote party: a new member is about to answer in this thread ──
            "mote_speaker" => {
                let id = s(ev, "id");
                self.status = None;
                self.streaming = true;
                if let Some(last) = self.messages.last_mut() {
                    if last.role == Role::Assistant {
                        last.streaming = false;
                    }
                }
                self.messages.push(UiMessage {
                    id: format!("local_assistant_{}_{}", self.messages.len(), id),
                    role: Role::Assistant,
                    speaker: Some(id),
                    streaming: true,
                    stream_started: Some(Instant::now()),
                    created_at: chrono::Utc::now().timestamp_millis(),
                    ..Default::default()
                });
            }
            "error" => {
                let text = s(ev, "text");
                self.error = Some(if text.is_empty() { "Something went wrong.".into() } else { text.clone() });
                self.streaming = false;
                self.drop_prompts();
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
                self.needs_setup = Some(s(ev, "message")).filter(|m| !m.is_empty()).or_else(|| Some("Add a model in Settings first: paste an API key or connect zWork Router.".into()));
                self.streaming = false;
                self.status = None;
                if let Some(msg) = self.messages.last_mut() {
                    msg.streaming = false;
                }
            }
            "done" | "end" => {
                self.streaming = false;
                self.drop_prompts();
                self.status = None;
                if let Some(msg) = self.messages.last_mut() {
                    if msg.role == Role::Assistant {
                        msg.streaming = false;
                        msg.artifact_build = None;
                    }
                }
                self.purge_empty_assistant();
            }
            "heartbeat" | "run_state" | "chat" => {}
            _ => {}
        }
    }

    /// Takes the prompt on screen away and returns it, so the answer can be sent.
    pub fn take_gate(&mut self) -> Option<PendingGate> {
        if self.pending_gates.is_empty() {
            return None;
        }
        let gate = self.pending_gates.remove(0);
        self.unmark_gate(&gate);
        Some(gate)
    }

    /// Takes the prompts that only ask about writing a file. Judged by the
    /// backend's reason, so a write it warns about for another reason (its own
    /// settings, say) still asks, and so does any shell command.
    pub fn take_gates_for_file_changes(&mut self) -> Vec<PendingGate> {
        let (edits, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending_gates)
            .into_iter()
            .partition(|g| matches!(g.tool.as_str(), "write" | "edit") && g.reason.starts_with(crate::plain::SAVES_FILE));
        self.pending_gates = rest;
        for gate in &edits {
            self.unmark_gate(gate);
        }
        edits
    }

    fn unmark_gate(&mut self, gate: &PendingGate) {
        for t in self.messages.iter_mut().flat_map(|m| m.tools.iter_mut()) {
            if t.pending_gate.as_deref() == Some(gate.gate_id.as_str()) {
                t.pending_gate = None;
            }
        }
    }

    /// The run is over: nothing waits for the user any more.
    pub fn drop_prompts(&mut self) {
        while self.take_gate().is_some() {}
        self.pending_question = None;
    }

    /// Before a failed message is sent again: takes it and its failed reply
    /// away, so it isn't shown twice.
    pub fn drop_failed_turn(&mut self) {
        while self.messages.last().is_some_and(|m| m.role == Role::Assistant) {
            self.messages.pop();
        }
        self.messages.pop();
        self.error = None;
        self.limit = None;
        self.needs_setup = None;
    }

    /// A chat that is on screen while its messages are still being fetched.
    pub fn opening(id: &str, title: String) -> Self {
        UiChat {
            server_id: (!id.starts_with("tmp_")).then(|| id.to_string()),
            loaded: false,
            loading: true,
            ..Self::new_temp(id.to_string(), title, String::new())
        }
    }

    /// The reply ended early (Stop, or the connection is gone). Returns the
    /// messages that were still waiting for it, so they aren't lost.
    pub fn cut_short(&mut self) -> Vec<String> {
        self.streaming = false;
        self.status = None;
        self.drop_prompts();
        if let Some(m) = self.messages.last_mut().filter(|m| m.role == Role::Assistant) {
            m.streaming = false;
            m.artifact_build = None;
        }
        std::mem::take(&mut self.queued).iter().map(|q| s(q, "text")).filter(|t| !t.trim().is_empty()).collect()
    }

    fn purge_empty_assistant(&mut self) {
        if let Some(last) = self.messages.last() {
            let empty = last.role == Role::Assistant
                && last.text.trim().is_empty()
                && last.thinking.trim().is_empty()
                && last.tools.is_empty()
                && last.subagents.is_empty()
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

impl PendingGate {
    fn from_json(v: &Value) -> Self {
        PendingGate {
            gate_id: s(v, "gate_id"),
            tool: s(v, "tool"),
            risk: s(v, "risk"),
            reason: s(v, "reason"),
            tool_use_id: s(v, "tool_use_id"),
            input: v.get("input").filter(|i| !i.is_null()).cloned(),
        }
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
                                label: step_label(&name, true),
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
                        "attachment" => {
                            if let Some(att) = UiAttachment::from_value(block) {
                                msg.attachments.push(att);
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

/// A list of strings (`crew_ids`); anything else in it is skipped.
pub fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// The messages a stopped reply hands back (`/stop` answers with both lists).
pub fn handed_back(answer: &Value) -> Vec<String> {
    let mut all = str_list(answer, "steer");
    all.extend(str_list(answer, "follow_up"));
    all
}

/// Puts text back in a message box without replacing what is already there.
pub fn add_to_draft(draft: &str, back: &str) -> String {
    if draft.trim().is_empty() { back.to_string() } else { format!("{back}\n\n{draft}") }
}

/// Drop one waiting message (the chip's x) from the queue list. Returns the
/// removed item's text, or None if no chip has that id.
pub fn remove_queued(items: &mut Vec<Value>, entry_id: &str) -> Option<String> {
    let at = items.iter().position(|i| i.get("entry_id").and_then(Value::as_str) == Some(entry_id))?;
    let item = items.remove(at);
    Some(item.get("text").and_then(Value::as_str).unwrap_or_default().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_reply_that_stops_moving_says_so() {
        let mut msg = UiMessage { streaming: true, text: "Half".into(), ..Default::default() };
        let ago = |secs| Instant::now().checked_sub(std::time::Duration::from_secs(secs));
        assert_eq!(quiet_line(msg.quiet_secs()), None);
        msg.last_progress = ago(10);
        assert_eq!(quiet_line(msg.quiet_secs()).as_deref(), Some("Still working…"));
        msg.last_progress = ago(60);
        assert!(quiet_line(msg.quiet_secs()).unwrap().contains("tries again"));
        msg.tools.push(UiTool::default());
        assert_eq!(quiet_line(msg.quiet_secs()), None, "a running step shows its own progress");
    }

    #[test]
    fn remove_queued_drops_only_the_matching_chip() {
        let mut q = vec![
            json!({"entry_id": "a", "kind": "steer", "text": "first"}),
            json!({"entry_id": "b", "kind": "steer", "text": "second"}),
        ];
        assert_eq!(remove_queued(&mut q, "a").as_deref(), Some("first"));
        assert_eq!(q.len(), 1);
        assert_eq!(remove_queued(&mut q, "nope"), None);
        assert_eq!(q[0]["entry_id"], "b");
    }

    #[test]
    fn stopping_hands_back_the_messages_that_were_waiting() {
        let mut c = UiChat::new_temp("tmp_x".into(), "T".into(), "m".into());
        c.push_user_message("a");
        c.push_assistant_placeholder();
        c.apply_event(&json!({"type":"queue","items":[{"entry_id":"1","text":"first"},{"entry_id":"2","text":"second"}]}));
        assert_eq!(c.cut_short(), ["first", "second"]);
        assert!(!c.streaming && !c.last_assistant().unwrap().streaming && c.queued.is_empty());
        assert_eq!(handed_back(&json!({"success":true,"steer":["now"],"follow_up":["later"]})), ["now", "later"]);
        assert_eq!(add_to_draft("typed since", "now"), "now\n\ntyped since");
        assert_eq!(add_to_draft(" ", "now"), "now");
    }

    #[test]
    fn a_reopened_chat_still_knows_the_command() {
        let gate = json!({"gate_id":"g","tool":"bash","reason":"Save or change \u{201c}b\u{201d} in /\n/b","tool_use_id":"t","input":{"command":"cp a /b && x"}});
        let c = UiChat::from_json(&json!({"id":"c1","messages":[],"gates":[gate]}));
        let g = &c.pending_gates[0];
        assert_eq!(crate::plain::ask(&g.reason, &g.tool, g.input.as_ref()).detail, "cp a /b && x");
    }

    #[test]
    fn a_step_is_marked_waiting_even_when_its_question_came_first() {
        let mut c = convo();
        c.apply_event(&json!({"type":"permission","tool":"bash","reason":"x","blocked":true,"gate_id":"g1","tool_use_id":"t1"}));
        c.apply_event(&json!({"type":"tool_use","id":"t1","name":"bash","input":{"command":"x"}}));
        assert_eq!(c.messages.last().unwrap().tools.last().unwrap().pending_gate.as_deref(), Some("g1"));
        c.take_gate();
        assert_eq!(c.messages.last().unwrap().tools.last().unwrap().pending_gate, None);
    }

    #[test]
    fn a_finished_step_keeps_the_words_the_backend_sent() {
        let mut c = convo();
        c.apply_event(&json!({"type":"tool_use","id":"t1","name":"read","input":{"path":"/a/b.csv"}}));
        let label = |c: &UiChat| c.messages.last().unwrap().tools.last().unwrap().label.clone();
        assert_eq!(label(&c), "Reading a file");
        c.apply_event(&json!({"type":"activity","id":"a1","label":"Read b.csv","done":true,"tool_use_id":"t1"}));
        c.apply_event(&json!({"type":"tool_result","tool":"read","ok":true,"message":"x","tool_use_id":"t1"}));
        assert_eq!(label(&c), "Read b.csv");
        // Refused: it never ran, so it doesn't say it did.
        c.apply_event(&json!({"type":"tool_use","id":"t2","name":"bash","input":{}}));
        c.apply_event(&json!({"type":"tool_result","tool":"bash","ok":false,"message":"no","tool_use_id":"t2"}));
        assert_eq!(label(&c), "Running a command (not done)");
    }

    #[test]
    fn retry_shows_the_message_once() {
        let mut c = convo();
        c.error = Some("lost".into());
        c.drop_failed_turn();
        c.push_user_message("b");
        assert_eq!(c.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["a", "A", "b"]);
        assert_eq!(c.error, None);
    }

    #[test]
    fn a_chat_being_opened_is_not_a_blank_new_one() {
        let c = UiChat::opening("c1", "Budget".into());
        assert!(c.loading && !c.loaded);
        assert_eq!((c.server_id.as_deref(), c.title.as_str()), (Some("c1"), "Budget"));
    }

    fn convo() -> UiChat {
        let mut c = UiChat::new_temp("tmp_x".into(), "T".into(), "m".into());
        for (r, t) in [(Role::User, "a"), (Role::Assistant, "A"), (Role::User, "b"), (Role::Assistant, "B")] {
            c.messages.push(UiMessage { id: format!("id_{t}"), role: r, text: t.into(), ..Default::default() });
        }
        c
    }

    #[test]
    fn spend_limit_and_setup_stop_a_send_without_an_empty_reply() {
        let mut c = convo();
        c.push_assistant_placeholder();
        c.streaming = true;
        c.apply_event(&serde_json::json!({"type": "spend_limit", "text": "Limit hit"}));
        assert_eq!(c.limit.as_deref(), Some("Limit hit"));
        assert!(!c.streaming);
        assert_eq!(c.messages.last().map(|m| m.text.as_str()), Some("B"));

        c.push_assistant_placeholder();
        c.apply_event(&serde_json::json!({"type": "needs_setup", "message": "Add a key"}));
        c.apply_event(&serde_json::json!({"type": "done"}));
        assert_eq!(c.needs_setup.as_deref(), Some("Add a key"));
        assert_eq!(c.messages.last().map(|m| m.text.as_str()), Some("B"));
    }

    #[test]
    fn edit_cuts_at_the_user_message_and_counts_users_before_it() {
        let mut c = convo();
        assert_eq!(c.user_index_at(2), 1);
        assert_eq!(c.user_index_at(0), 0);
        assert!(!c.cut_from_user(1), "a reply can't be edited");
        assert_eq!(c.messages.len(), 4);
        assert!(c.cut_from_user(2));
        assert_eq!(c.messages.len(), 2);
        assert_eq!(c.messages.last().unwrap().text, "A");
        assert!(!c.cut_from_user(9));
    }

    #[test]
    fn regenerate_keeps_the_user_message_and_drops_the_reply() {
        let mut c = convo();
        assert!(c.cut_reply(0).is_none(), "a user message isn't a reply");
        let (u, id, text) = c.cut_reply(3).unwrap();
        assert_eq!((u, id.as_str(), text.as_str()), (2, "id_b", "b"));
        assert_eq!(c.messages.len(), 3);
        assert_eq!(c.messages.last().unwrap().role, Role::User);
    }

    /// The event exactly as the backend sends it (harness_turn.rs, permission_gate).
    fn gate_event(gate: &str, step: &str) -> Value {
        json!({"type":"permission","tool":"bash","reason":"Deletes files","blocked":true,"gate_id":gate,"tool_use_id":step})
    }

    #[test]
    fn a_step_that_needs_an_ok_asks_instead_of_failing() {
        let mut c = UiChat::new_temp("tmp_1".into(), "T".into(), "m".into());
        c.push_user_message("clean up");
        c.push_assistant_placeholder();
        for id in ["t1", "t2"] {
            c.apply_event(&json!({"type":"tool_use","id":id,"name":"bash","input":{"command":"rm x"}}));
        }
        c.apply_event(&gate_event("g1", "t1"));
        c.apply_event(&gate_event("g2", "t2"));
        assert_eq!(c.error, None);
        assert_eq!(c.pending_gates[0].reason, "Deletes files");
        assert_eq!(c.last_assistant().unwrap().tools[0].pending_gate.as_deref(), Some("g1"));
        // Progress of the first step isn't shown on the second, which still waits.
        c.apply_event(&json!({"type":"activity","id":"a1","label":"Ran a command","done":true,"tool_use_id":"t1"}));
        assert!(c.last_assistant().unwrap().tools[0].done && !c.last_assistant().unwrap().tools[1].done);
        // A replayed event doesn't ask twice; answering the first shows the second.
        c.apply_event(&gate_event("g2", "t2"));
        assert_eq!(c.take_gate().unwrap().gate_id, "g1");
        assert_eq!(c.last_assistant().unwrap().tools[0].pending_gate, None);
        assert_eq!(c.pending_gates.len(), 1);
        // Timed out without an answer: the prompt goes away by itself.
        c.apply_event(&json!({"type":"tool_result","tool":"bash","ok":false,"message":"no","tool_use_id":"t2"}));
        assert!(c.take_gate().is_none());
        // No gate to answer: only then is it an error.
        c.apply_event(&json!({"type":"permission","tool":"bash","reason":"Not allowed","blocked":true}));
        assert_eq!(c.error.as_deref(), Some("Not allowed"));
    }

    #[test]
    fn only_plain_file_changes_pass_without_asking() {
        let gate = |id: &str, tool: &str, reason: &str| json!({"gate_id":id,"tool":tool,"reason":reason,"tool_use_id":id});
        let mut c = UiChat::from_json(&json!({"id":"c1","messages":[],"gates":[
            gate("1", "write", "Save or change \u{201c}a.txt\u{201d} in your Documents folder\n/home/me/Documents/a.txt"),
            gate("2", "bash", "Save or change \u{201c}a.txt\u{201d} in your Documents folder\n/home/me/Documents/a.txt"),
            gate("3", "edit", "Writing to sensitive backend configuration file: 'settings.json'"),
            gate("4", "bash", "Run a command that may not be undoable\nrm -rf x"),
        ]}));
        let ids = |g: &[PendingGate]| g.iter().map(|g| g.gate_id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&c.take_gates_for_file_changes()), ["1"]);
        assert_eq!(ids(&c.pending_gates), ["2", "3", "4"]);
    }

    #[test]
    fn prompts_go_when_the_run_ends_and_come_with_a_polled_group_chat() {
        let mut c = UiChat::from_json(&json!({"id":"c1","messages":[],"gates":[{"gate_id":"g","tool":"bash","reason":"r","tool_use_id":"t"}]}));
        assert_eq!(c.pending_gates[0].gate_id, "g");
        c.apply_event(&json!({"type":"ask_question","question_id":"q","question":"Which one?","options":["A"]}));
        c.apply_event(&json!({"type":"done"}));
        assert!(c.pending_gates.is_empty() && c.pending_question.is_none());
    }

    #[test]
    fn applies_streaming_deltas_and_tools() {
        let mut chat = UiChat::new_temp("tmp_1".into(), "Test".into(), "m".into());
        chat.push_user_message("hi");
        chat.push_assistant_placeholder();
        chat.apply_event(&json!({"type":"delta","text":"Half an ans"}));
        chat.apply_event(&json!({"type":"retry","text":"Half an ans"}));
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

    #[test]
    fn subagent_events_build_a_live_board() {
        let mut chat = UiChat::new_temp("t".into(), "T".into(), "m".into());
        chat.push_assistant_placeholder();
        chat.apply_event(&json!({
            "type":"subagent_started","task_id":"s1","title":"Pricing research",
            "description":"Find current prices","model":"claude-sonnet","depth":0,"tool_use_id":"tc1"
        }));
        chat.apply_event(&json!({"type":"subagent_activity","task_id":"s1","label":"Searching the web for “acme pricing”"}));
        chat.apply_event(&json!({"type":"subagent_delta","task_id":"s1","text":"Acme is $20"}));
        let sub = &chat.messages.last().unwrap().subagents[0];
        assert_eq!(sub.title, "Pricing research");
        assert_eq!(sub.model, "claude-sonnet");
        assert_eq!(sub.tool_use_id, "tc1");
        assert!(sub.is_running());
        assert!(sub.expanded);
        assert_eq!(sub.activity, "Searching the web for “acme pricing”");
        assert_eq!(sub.output, "Acme is $20");

        // A nested sub-agent attaches to its parent.
        chat.apply_event(&json!({
            "type":"subagent_started","task_id":"s2","title":"Child check","description":"Check one page",
            "model":"claude-haiku","depth":1,"parent_task_id":"s1","tool_use_id":"tc1"
        }));
        assert_eq!(chat.messages.last().unwrap().subagents.len(), 2);
        assert_eq!(chat.messages.last().unwrap().subagents[1].parent_id, "s1");

        chat.apply_event(&json!({
            "type":"subagent_done","task_id":"s1","result":"Acme is $20 per seat","turns":4,
            "duration_ms":4200,"model":"claude-sonnet"
        }));
        let msg = chat.messages.last().unwrap();
        let sub = &msg.subagents[0];
        assert_eq!(sub.status, "done");
        assert_eq!(sub.output, "Acme is $20 per seat");
        assert_eq!(sub.turns, Some(4));
        assert_eq!(sub.duration_ms, Some(4200));
        assert!(!sub.expanded);
        // The other sub-agent is still running.
        assert!(msg.subagents[1].is_running());
    }

    #[test]
    fn mote_speaker_rotates_to_a_new_party_bubble() {
        let mut chat = UiChat::new_temp("t".into(), "Party".into(), "m".into());
        chat.push_user_message("hi everyone");
        chat.apply_event(&json!({"type":"mote_speaker","id":"mote_a","name":"Nova","look":"aurora"}));
        chat.apply_event(&json!({"type":"delta","text":"Hey from Nova"}));
        chat.apply_event(&json!({"type":"done"}));
        chat.apply_event(&json!({"type":"mote_speaker","id":"mote_b","name":"Ember","look":"ember"}));
        chat.apply_event(&json!({"type":"delta","text":"And Ember here"}));
        let assistants: Vec<&UiMessage> = chat
            .messages
            .iter()
            .filter(|m| m.role == Role::Assistant)
            .collect();
        assert_eq!(assistants.len(), 2);
        assert_eq!(assistants[0].speaker.as_deref(), Some("mote_a"));
        assert_eq!(assistants[0].text, "Hey from Nova");
        assert!(!assistants[0].streaming);
        assert_eq!(assistants[1].speaker.as_deref(), Some("mote_b"));
        assert_eq!(assistants[1].text, "And Ember here");
    }

    #[test]
    fn parses_attachments_from_history_and_keeps_text() {
        let row = json!({
            "id": "m1",
            "role": "user",
            "created_at": 1700000000000i64,
            "content": [
                {"type": "text", "text": "summarize this"},
                {"type": "attachment", "name": "report.pdf", "mime": "application/pdf", "kind": "file", "size": 4096, "path": "C:\\docs\\report.pdf"},
                {"type": "attachment", "name": "shot.png", "mime": "image/png", "kind": "image", "size": 2048, "path": "C:\\docs\\shot.png"}
            ]
        });
        let msg = parse_message(&row);
        assert_eq!(msg.text, "summarize this");
        assert_eq!(msg.attachments.len(), 2);
        assert_eq!(msg.attachments[0].name, "report.pdf");
        assert_eq!(msg.attachments[0].kind, "file");
        assert_eq!(msg.attachments[0].size, 4096);
        assert_eq!(msg.attachments[0].path, "C:\\docs\\report.pdf");
        assert_eq!(msg.attachments[1].kind, "image");
        assert_eq!(msg.attachments[1].mime, "image/png");
    }

    #[test]
    fn parses_attachment_only_history_row() {
        let row = json!({
            "id": "m2",
            "role": "user",
            "content": [
                {"type": "attachment", "name": "photo.jpg", "mime": "image/jpeg", "kind": "image", "size": 10, "path": "/tmp/photo.jpg"}
            ]
        });
        let msg = parse_message(&row);
        assert!(msg.text.is_empty());
        assert_eq!(msg.attachments.len(), 1);
        assert_eq!(msg.attachments[0].name, "photo.jpg");
    }

    #[test]
    fn attachment_sizes_read_well() {
        for (bytes, label) in [(0, ""), (512, "512 B"), (2048, "2 KB"), (3 * 1024 * 1024, "3.0 MB")] {
            assert_eq!(attachment_size_label(bytes), label);
        }
    }

    #[test]
    fn push_user_message_with_attachments_sets_first_bubble() {
        let mut chat = UiChat::new_temp("tmp_a".into(), "Files".into(), "m".into());
        let att = UiAttachment {
            id: "att_1".into(),
            name: "a.txt".into(),
            mime: "text/plain".into(),
            kind: "file".into(),
            size: 3,
            path: "C:\\a.txt".into(),
        };
        chat.push_user_message_with_attachments("", std::slice::from_ref(&att));
        assert_eq!(chat.messages.len(), 1);
        assert!(chat.messages[0].text.is_empty());
        assert_eq!(chat.messages[0].attachments.len(), 1);
        assert_eq!(chat.messages[0].attachments[0].name, "a.txt");
        chat.push_user_message("plain");
        assert!(chat.messages[1].attachments.is_empty());
    }
}
