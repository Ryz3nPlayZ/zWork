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
    /// The shape `POST /api/chat/stream` expects in `attachments[]`.
    pub fn to_wire(&self) -> Value {
        serde_json::json!({
            "client_id": self.id,
            "name": self.name,
            "path": self.path,
            "mime": self.mime,
            "kind": self.kind,
            "size": self.size,
        })
    }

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

/// MIME type from a file name, covering the formats the picker offers.
pub fn mime_from_name(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "yaml" | "yml" => "text/yaml",
        "py" => "text/x-python",
        "js" | "jsx" => "text/javascript",
        "ts" | "tsx" => "text/typescript",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "xml" => "text/xml",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "xlsm" => "application/vnd.ms-excel.sheet.macroEnabled.12",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ppt" => "application/vnd.ms-powerpoint",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "zip" => "application/zip",
        _ => "application/octet-stream",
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
                        last.finish_timing();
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
    fn attachment_wire_roundtrip_and_helpers() {
        let att = UiAttachment {
            id: "att_1".into(),
            name: "Budget.xlsx".into(),
            mime: mime_from_name("Budget.xlsx").into(),
            kind: "file".into(),
            size: 2048,
            path: "C:\\tmp\\Budget.xlsx".into(),
        };
        let wire = att.to_wire();
        assert_eq!(wire["client_id"], "att_1");
        assert_eq!(wire["path"], "C:\\tmp\\Budget.xlsx");
        assert_eq!(wire["mime"], "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
        let back = UiAttachment::from_value(&wire).unwrap();
        assert_eq!(back.name, "Budget.xlsx");
        assert_eq!(back.kind, "file");
        assert_eq!(back.size, 2048);
        assert_eq!(mime_from_name("photo.JPG"), "image/jpeg");
        assert_eq!(mime_from_name("notes.md"), "text/markdown");
        assert_eq!(mime_from_name("mystery"), "application/octet-stream");
        assert_eq!(attachment_size_label(512), "512 B");
        assert_eq!(attachment_size_label(2048), "2 KB");
        assert_eq!(attachment_size_label(3 * 1024 * 1024), "3.0 MB");
        assert_eq!(attachment_size_label(0), "");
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
