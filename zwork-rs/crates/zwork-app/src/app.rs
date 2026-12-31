//! Application state and event loop for the native zWork app.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::*;
use serde_json::{json, Value};

use crate::api::{Api, ApiError, CloudApi};
use crate::backend::{Backend, BackendPaths, Health};
use crate::cloud_auth::{cloud_error_text, google_desktop_auth};
use crate::model::{s, ChatSummaryUi, UiAttachment, UiChat};
use crate::prefs::{prefs_path, Prefs};
use crate::runtime::runtime;
use crate::slash::{self, SlashItem};
use crate::theme::Palette;
use crate::ui::artifact::{ArtifactPreview, OpenArtifact};

/// Fork transition timings (ms): the source thread splits apart, then the copied
/// thread's halves converge into the new chat.
pub const FORK_SPLIT_MS: u64 = 260;
pub const FORK_MERGE_MS: u64 = 380;
/// Grace period before a "thinking" placeholder appears for a fresh reply —
/// quick answers never flash a thinking indicator.
pub const THINKING_REVEAL_MS: u64 = 700;

gpui_kit::actions!(
    zwork,
    [ActionNewChat, ActionToggleSidebar, ActionFocusComposer, ActionOpenSettings, ActionQuit, ActionSearch, ActionShortcuts, ActionAllChats]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Boot,
    Login,
    Onboarding,
    Main,
}

/// What became of the sign-in saved on this computer.
#[derive(Debug)]
pub enum SavedSession {
    None,
    Valid(Value),
    /// The service refused it (401 or 403): the only reason to forget it.
    Refused(String),
    /// No answer, or the service is having trouble. Says nothing about the sign-in.
    Unknown,
}

impl SavedSession {
    fn from_answer(answer: Result<Value, crate::api::ApiError>) -> Self {
        match answer {
            Ok(v) => SavedSession::Valid(v.get("user").cloned().unwrap_or(v)),
            Err(e @ crate::api::ApiError::Status { status: 401 | 403, .. }) => SavedSession::Refused(cloud_error_text(&e)),
            Err(_) => SavedSession::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Chat,
    Today,
    Inbox,
    Mail,
    Notes,
    Meetings,
    Scheduled,
    Projects,
    Motes,
    Settings,
    Finance,
    Crew,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Profile,
    Account,
    General,
    Appearance,
    Models,
    Usage,
    Computer,
    Connectors,
    Skills,
    Memory,
    Privacy,
    Keys,
    About,
}

/// Where deleting the account stands. `Done` stays until the next sign-in, so the sign-in screen can say it.
#[derive(Clone, Copy, PartialEq)]
pub enum AccountDelete {
    No,
    Running,
    Failed,
    Done,
}

pub enum AppEvent {
    BackendReady { healthy: bool, crashed: bool, detail: Option<String> },
    /// The backend stopped answering, or answers again, after the app had started.
    BackendUp(bool),
    SessionChecked { session: SavedSession, token: String },
    Boot {
        settings: Result<Value, String>,
        providers: Result<Value, String>,
        chats: Result<Value, String>,
        onboard: Result<Value, String>,
        me: Result<Value, String>,
    },
    AuthSuccess { token: String, user: Value },
    AuthError(String),
    SignedOut,
    /// Whether the account is gone; if not, it's still there.
    AccountDeleted(bool),
    /// The cloud's answer to the team-model notice: the account as it is now, then model `id` is picked.
    TeamNoticeSaved { id: String, user: Result<Value, String> },
    /// One event of a quick-control run (`seq` names the run).
    Pilot { seq: u64, ev: Value },
    Stream { key: String, event: Value },
    StreamClosed { key: String, error: Option<String> },
    ChatLoaded { key: String, chat: Value },
    ChatLoadFailed { key: String, error: String },
    ChatForked { seq: u64, result: Result<Value, String> },
    ChatsList(Vec<Value>),
    ChatDeleted { id: String },
    ChatMoved { id: String, project_id: String },
    SettingsUpdated { settings: Result<Value, String>, providers: Result<Value, String>, note: Option<String> },
    CloudSyncFailed,
    Onboarded,
    Toast(String),
    TodayLoaded(Result<Value, String>),
    /// "Prep me for this" finished: the brief note, or what went wrong.
    PrepDone(Result<Value, String>),
    InboxLoaded(Result<Value, String>),
    SchedulesLoaded(Result<Value, String>),
    NotesLoaded(Result<Value, String>),
    NoteLoaded { id: String, result: Result<Value, String> },
    /// `saved_as` is the note's id now, or None when the save failed.
    NoteSaved { id: String, saved_as: Option<String> },
    ProjectsLoaded(Result<Value, String>),
    ProjectCreated(Result<Value, String>),
    /// Rename/instructions saved (Ok) or the project removed; closes the dialog.
    ProjectSaved(Result<String, String>),
    ProjectContextLoaded { id: String, content: String },
    ScheduleSaved(Result<(), String>),
    MotesLoaded(Result<Value, String>),
    /// Background poll of `/api/motes` (keeps the working indicator and the
    /// job activity/updates fresh without disturbing any open form).
    MotesPolled(Result<Value, String>),
    /// A message steered into a live Mote reply was accepted; `items` is the
    /// refreshed queue snapshot for the waiting-message chips.
    MoteQueueSynced { chat_key: String, items: Value },
    /// A steer couldn't attach (the reply ended first): put the text back in
    /// the Motes composer so nothing is lost.
    MoteResendText(String),
    /// A steer in a regular chat couldn't attach: restore the composer text.
    ComposerRestore { key: String, text: String },
    /// The open chat's earlier versions (Versions menu), or why they didn't load.
    ChatBranches { key: String, result: Result<Vec<Value>, String> },
    /// A picked file was read; its chip shows while the upload runs.
    AttachAdded(crate::attach::Attachment),
    /// The backend saved the file (`Ok(path)`) or the upload failed.
    AttachUploaded { id: String, result: Result<String, String> },
    /// A party create/update request finished (payload or error text).
    PartySaved(Result<Value, String>),
    /// A party delete request finished; reload the Motes payload either way.
    PartyDeleted(Result<Value, String>),
    /// A new-mote request finished (payload including `saved_id`, or error).
    MoteCreated(Result<Value, String>),
    DictationPartial { seq: u64, text: String },
    DictationDone { seq: u64, lead: String, result: Result<String, String> },
    DictationNote { seq: u64, note: Option<String> },
    UsageLoaded(Result<Value, String>),
    AnalyticsLoaded(Result<Value, String>),
    CatalogLoaded(Result<Value, String>),
    ChatDetailForAction(Value),
    CrewLoaded(Value),
    /// `/api/commands` (prompt files + skills) arrived; merge into the slash menu.
    CommandsLoaded(Result<Value, String>),
    /// Headless-browser screenshot for a web/SVG artifact preview finished.
    /// `dark` is the theme it was rendered for; stale-theme results are dropped.
    ArtifactPreview { key: String, result: Result<(PathBuf, f32), String>, theme: String },
    /// A native inline WebView2 controller appeared/disappeared or an
    /// environment handler finished. Triggers a repaint so bounds are applied.
    ArtifactsChanged,
    /// A desktop notification (chat or Mote reply finished in the background)
    /// was clicked. Handled on the next render, where a Window is available.
    NotificationClicked { chat_id: String, is_mote: bool },
}

/// Diameter (logical px) of the circular crop viewport in the avatar editor.
pub const AVATAR_STAGE: f32 = 320.0;

/// State for the full-screen profile picture crop editor.
pub struct AvatarCropState {
    /// The picked image file (kept for reference; saving writes a new PNG).
    pub src: std::path::PathBuf,
    /// Decoded working image, capped to 2048px (used when saving the crop).
    pub image: image::DynamicImage,
    /// Small copy (≤ 720px) used to render the live circular preview quickly.
    pub preview: image::DynamicImage,
    /// Preview zoom, 1.0 (image covers the circle) to 3.0.
    pub zoom: f32,
    /// Pan offset in stage pixels from the centered cover position.
    pub pan: (f32, f32),
    /// Last pointer position while dragging, in window pixels.
    pub drag_last: Option<(f32, f32)>,
    /// Latest generated circular preview PNG (GPUI clips rectangles only, so
    /// the circle is baked into the bitmap's alpha channel).
    pub preview_path: Option<std::path::PathBuf>,
    pub preview_seq: u64,
    /// Throttles preview regeneration while dragging.
    pub last_preview: Option<Instant>,
}

/// Display geometry for the crop preview: `(display_w, display_h, left, top)`
/// in stage pixels. At `zoom = 1.0` the shorter side covers the circle; `pan`
/// shifts the image within the bounds that still keep the circle filled.
pub fn avatar_crop_layout(image_w: u32, image_h: u32, zoom: f32, pan: (f32, f32), stage: f32) -> (f32, f32, f32, f32) {
    let iw = image_w.max(1) as f32;
    let ih = image_h.max(1) as f32;
    let base = stage / iw.min(ih);
    let z = zoom.clamp(1.0, 3.0);
    let dw = iw * base * z;
    let dh = ih * base * z;
    let max_dx = ((dw - stage) * 0.5).max(0.0);
    let max_dy = ((dh - stage) * 0.5).max(0.0);
    let dx = pan.0.clamp(-max_dx, max_dx);
    let dy = pan.1.clamp(-max_dy, max_dy);
    let left = (stage - dw) * 0.5 + dx;
    let top = (stage - dh) * 0.5 + dy;
    (dw, dh, left, top)
}

/// Registers zWork's AppUserModelID under HKCU so Windows toasts show our name
/// as the source app (unpackaged desktop apps need this for their own name).
#[cfg(target_os = "windows")]
fn ensure_notification_app_id(app_id: &str) {
    if let Ok(key) = windows_registry::CURRENT_USER.create(format!("SOFTWARE\\Classes\\AppUserModelId\\{app_id}")) {
        let _ = key.set_string("DisplayName", crate::backend::APP_NAME);
        let _ = key.set_string("IconBackgroundColor", "0");
        if let Ok(exe) = std::env::current_exe() {
            let _ = key.set_hstring("IconUri", &exe.as_path().into());
        }
    }
}

/// One clean line for a desktop notification: artifact blocks, code fences and
/// common markdown markers are stripped, whitespace collapsed, length capped.
fn notification_snippet(raw: &str) -> String {
    let mut text = String::new();
    let mut rest = raw;
    loop {
        let lower = rest.to_ascii_lowercase();
        let doc = lower.find("[[document");
        let art = lower.find("[[artifact");
        let pos = match (doc, art) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(pos) = pos else {
            text.push_str(rest);
            break;
        };
        text.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let tail_lower = tail.to_ascii_lowercase();
        let close_len = if tail_lower.starts_with("[[document") {
            tail_lower.find("[[/document]]").map(|i| i + "[[/document]]".len())
        } else {
            tail_lower.find("[[/artifact]]").map(|i| i + "[[/artifact]]".len())
        };
        match close_len {
            Some(end) => rest = &tail[end..],
            None => {
                rest = "";
                break;
            }
        }
    }
    let cleaned = text
        .replace("```", " ")
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .replace('#', "");
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == '-' || c == '*' || c == '>' || c.is_whitespace()).trim();
    if trimmed.is_empty() {
        return "Replied".to_string();
    }
    let mut out: String = trimmed.chars().take(160).collect();
    if trimmed.chars().count() > 160 {
        out.push('…');
    }
    out
}

pub struct Root {
    pub backend: Backend,
    pub api: Api,
    pub cloud: CloudApi,
    pub tx: async_channel::Sender<AppEvent>,
    pub rx: async_channel::Receiver<AppEvent>,
    _events_task: Option<Task<()>>,
    _tick_task: Option<Task<()>>,
    _subs: Vec<Subscription>,

    pub prefs: Prefs,
    pub prefs_path: PathBuf,
    pub palette: Palette,
    pub focus_handle: FocusHandle,
    pub screen: Screen,
    pub view: View,
    pub boot_error: Option<String>,
    pub backend_ready: bool,
    /// The first screen after the start screen is in the log.
    pub start_logged: bool,
    pub offline: bool,
    pub local_mode: bool,
    pub user: Option<Value>,
    pub auth_busy: bool,
    pub auth_error: Option<String>,
    pub account_delete: AccountDelete,
    pub onboard_job: Option<String>,

    // Core data
    pub settings: Value,
    pub providers: Value,
    pub me: Value,
    pub onboard: Value,
    pub usage: Value,
    /// Cloud plan usage summary from `GET /api/analytics/summary`.
    pub analytics: Value,
    pub analytics_loaded: bool,
    pub analytics_failed: bool,
    pub usage_loaded: bool,
    pub usage_failed: bool,
    /// Messages range picker on the Usage page: 7 or 30 days.
    pub usage_range_days: u8,
    pub chat_summaries: Vec<ChatSummaryUi>,
    pub chats: HashMap<String, UiChat>,
    pub chat_aliases: HashMap<String, String>,
    pub active_chat_id: Option<String>,
    /// Resolved chat ids whose reply finished while the user was looking at a
    /// different chat or page. Shown as a small static dot in the sidebar (and
    /// on the Motes nav row for chat with a mote) until that chat is opened.
    pub finished_notices: std::collections::HashSet<String>,
    /// Chat (or Motes page) to open after a desktop notification was clicked.
    pub pending_notification_open: Option<(String, bool)>,
    pub sidebar_open: bool,

    // Composer
    pub composer: Entity<TextareaState>,
    /// All slash-menu entries: default templates, client built-ins, and the
    /// sidecar's prompt-file commands + skills.
    pub slash_commands: Vec<SlashItem>,
    /// Whether the `/` completion menu is open for the composer draft.
    pub slash_open: bool,
    pub slash_matches: Vec<SlashItem>,
    pub slash_index: usize,
    /// Byte range of the active `/trigger` token in the composer text.
    pub slash_start: usize,
    pub slash_end: usize,
    pub slash_query: String,
    pub model: String,
    pub show_model_picker: bool,
    /// Dedicated "Connect your model" window/dialog (opened from the model menu).
    pub model_connect_open: bool,
    /// Separate "Thinking" (effort) dropdown next to the model button.
    pub effort_menu_open: bool,
    /// Continuous-feeling thinking/effort slider state (5 steps).
    pub effort_slider: Entity<SliderState>,
    pub placeholder_synced: String,
    pub account_menu_open: bool,
    /// Abort handles for every chat currently streaming, keyed by canonical
    /// chat key. Several chats can reply at once (keep working in one chat
    /// while another finishes in the background).
    pub stream_tasks: HashMap<String, tokio::task::AbortHandle>,
    /// Canonical keys of every chat with an in-flight reply right now.
    pub streaming_keys: HashSet<String>,
    /// Last event number seen per streaming chat, so Retry can re-attach to a run that is still going.
    pub stream_seq: HashMap<String, i64>,
    /// Chats stopped before the backend told us their id: stopped for real once it does.
    pub stop_wanted: HashSet<String>,
    pub scroll: ScrollHandle,
    /// Whether the message list should keep auto-scrolling to the bottom as the
    /// reply streams. Cleared when the user scrolls up (so they can read while
    /// it thinks/streams) and restored when they scroll back to the bottom or
    /// send a new message.
    pub stream_follow: bool,
    /// Scroll state for the sidebar's Projects + Chats column. Rows call
    /// `.occlude()` to beat the window drag surface, which also hides the
    /// scroll container's hitbox from the wheel; rows forward scroll events
    /// here through `forward_sidebar_scroll`.
    pub sidebar_scroll: ScrollHandle,
    /// The same for the project pane the sidebar slides into.
    pub sidebar_project_scroll: ScrollHandle,
    pub editing_gate: bool,

    // Chat motion / interaction state
    /// True while the landing collapses after the first message is sent.
    pub landing_exiting: bool,
    landing_task: Option<Task<()>>,
    /// Assistant message row currently hovered (chat key, message index).
    pub hover_msg: Option<(String, usize)>,
    /// User message being edited in place (chat key, message index).
    pub editing_msg: Option<(String, usize)>,
    pub edit_input: Entity<TextareaState>,
    /// Fork transition: source chat + reply index splitting apart while the copy is made.
    pub fork_split: Option<(String, usize)>,
    /// Fork transition: newly opened forked chat + sequence for its merge-in animation.
    pub fork_merge: Option<(String, u64)>,
    fork_pending: Option<Value>,
    fork_split_done: bool,
    pub fork_seq: u64,
    fork_task: Option<Task<()>>,
    /// Copy feedback key ("msg:…" for replies, "md:…" for code blocks) + when it was copied.
    pub copied: Option<(String, Instant)>,
    /// Button currently held down (drives the 0.97 press-scale animation).
    pub pressed_btn: Option<String>,
    /// Artifact currently open in the right-hand side panel (Claude-style).
    pub artifact_open: Option<OpenArtifact>,
    /// Rendered previews for HTML/SVG artifacts, keyed by artifact id.
    pub artifact_previews: HashMap<String, ArtifactPreview>,
    /// Artifact previews currently being rendered (guards against duplicate
    /// headless-browser jobs when the same inline card re-renders every frame).
    pub artifact_preview_pending: std::cell::RefCell<std::collections::HashSet<String>>,
    /// Last partial-document bucket written to each live-building preview HTML
    /// file (`build_*.html`), so the embedded preview only reloads when enough
    /// new content has arrived.
    pub artifact_build_written: std::cell::RefCell<std::collections::HashMap<String, usize>>,
    /// Native inline WebView2 controllers for interactive HTML/SVG artifacts.
    pub artifact_webviews: crate::ui::webview::ArtifactWebviews,
    /// Monotonic id so each artifact panel open/slide-in replay is unique.
    pub artifact_seq: u64,
    /// Security preset dropdown above the composer.
    pub preset_menu_open: bool,
    /// Crew picker dropdown above the composer (mutually exclusive with preset/model).
    pub crew_menu_open: bool,
    /// Crew members fetched from GET /api/crew (may be empty on a fresh profile).
    pub crew_members: Vec<Value>,
    /// Crew member chosen for new messages (None = "No crew member").
    pub crew_selected_id: Option<String>,
    /// Dictation state: live mic capture, final whisper pass, and the aura fade.
    pub voice_listening: bool,
    /// The recording writes into the Motes message box, not the main one.
    pub voice_into_mote: bool,
    /// Dictated text for the Motes box, applied with a Window (like `pending_composer_set`).
    pub pending_mote_set: Option<String>,
    /// True while the voice glow is mounted (kept briefly after stop so it can fade out).
    pub voice_glow: bool,
    /// Recording stopped and the speech model is turning it into text.
    pub voice_writing: bool,
    /// Small status line under the composer while the speech model downloads.
    pub voice_note: Option<String>,
    /// Microphone picker popover above the composer mic button.
    pub mic_menu_open: bool,
    pub mic_devices: Vec<String>,
    pub mic_default_name: Option<String>,
    /// Existing composer text (plus a trailing space) that dictation appends to.
    voice_lead: String,
    /// Monotonic run id so results from an older recording are ignored.
    voice_seq: u64,
    voice_recorder: Option<crate::dictation::Recorder>,
    /// Composer text waiting to be applied in `Render::render` (which has a Window).
    pub pending_composer_set: Option<String>,
    /// What a chat was just started with: Home's box still holds it, and lets go of it now.
    pub home_ask_arrived: Option<String>,
    /// Put the cursor in the message box: at start, and once the open chat has loaded.
    pub pending_composer_focus: bool,
    /// What was typed but not sent, with its files, by [`Root::draft_key`].
    drafts: HashMap<String, (String, Vec<crate::attach::Attachment>)>,
    /// Whose text is in the message box now.
    pub(crate) draft_for: String,
    composer_voice_task: Option<Task<()>>,
    /// Thinking-globe hand-off: (chat key, assistant message index, generation).
    /// Set when a reply finishes so the spinning globe can cross-fade into its
    /// resting frame; cleared once the fade window is over.
    pub globe_linger: Option<(String, usize, u64)>,
    globe_linger_seq: u64,
    globe_linger_task: Option<Task<()>>,
    /// Todo panel override (None = follow the list: open while working, folded when all done).
    pub todo_collapsed: Option<bool>,
    pub todo_collapsed_chat: Option<String>,

    // Chat header / inline cards (chat parity)
    /// Inline chat-title rename editor (Enter commits, Escape cancels).
    pub chat_title_input: Entity<InputState>,
    pub chat_renaming: bool,
    /// Whether the pointer is over the header title button (reveals the pencil).
    pub chat_title_hover: bool,
    pub chat_export_open: bool,
    pub chat_versions_open: bool,
    /// Earlier versions of the open chat: (chat key, list or error); None while loading.
    pub chat_branches: Option<(String, Result<Vec<Value>, String>)>,
    /// Free-text answer row inside the composer's question card.
    pub chat_question_input: Entity<InputState>,
    /// "Tell zWork what to do instead" row inside the permission card.
    pub chat_gate_input: Entity<InputState>,

    // Secondary views
    pub today: Value,
    pub inbox: Value,
    pub schedules: Value,
    pub notes: Vec<Value>,
    pub projects: Value,
    /// "New project" dialog state.
    pub project_modal_open: bool,
    /// The keyboard shortcuts window (Ctrl+/ or the account menu).
    pub shortcuts_open: bool,
    /// A picture open full size over the app.
    pub(crate) lightbox: Option<crate::ui::views::lightbox::Lightbox>,
    /// The question on screen before something that can't be taken back.
    pub(crate) confirm: Option<crate::ui::page::Confirm>,
    /// The open question is a notice to accept, so its yes isn't red.
    pub(crate) confirm_notice: bool,
    /// The box to tick under the open question, if it has one.
    pub(crate) confirm_also: Option<SharedString>,
    /// Quick control's bar: its run, lines and windows (ui/pilot.rs).
    pub(crate) pilot: crate::ui::pilot::Pilot,
    pub(crate) pilot_input: Entity<InputState>,
    /// Stop in the bar's question, which takes the keyboard when it appears.
    pub(crate) pilot_stop_focus: FocusHandle,
    /// The one open "…" menu of the new page parts.
    pub(crate) open_menu: Option<crate::ui::page::Menu>,
    /// The page Settings was opened from, with the open project.
    pub(crate) settings_from: (View, Option<String>),
    pub notes_failed: bool,
    /// The project whose page is open; None shows the list of projects.
    pub active_project: Option<String>,
    /// The project the sidebar has slid into, if any ("All chats" slides back).
    pub sidebar_project: Option<String>,
    pub palette_open: bool,
    pub palette_index: usize,
    pub palette_input: Entity<InputState>,
    pub palette_scroll: ScrollHandle,
    pub project_name_input: Entity<InputState>,
    pub project_desc_input: Entity<TextareaState>,
    pub project_creating: bool,
    pub project_error: Option<String>,
    /// The last try to load Home's day failed; what came before stays on screen.
    pub today_failed: bool,
    pub home_ask_input: Entity<InputState>,
    /// The "Describe a task" box at the top of Scheduled.
    pub sched_describe_input: Entity<InputState>,
    pub inbox_loaded: bool,
    pub inbox_failed: bool,
    pub schedules_failed: bool,
    pub schedules_loaded: bool,
    pub notes_loaded: bool,
    pub projects_loaded: bool,
    pub notes_query: String,
    pub notes_query_input: Entity<InputState>,
    pub schedule_title_input: Entity<InputState>,
    pub schedule_prompt_input: Entity<TextareaState>,
    pub schedule_interval_input: Entity<InputState>,
    pub schedule_time_input: Entity<InputState>,
    /// The New/Edit scheduled task dialog; None when closed.
    pub sched_form: Option<crate::schedule::Form>,
    /// Set while the Edit project dialog is open: the project being edited.
    pub project_edit_id: Option<String>,
    pub project_instr_input: Entity<TextareaState>,
    /// Instructions as loaded (None until they arrive: never overwrite what we haven't seen).
    pub project_instr_orig: Option<String>,
    pub project_instr_pending: Option<String>,
    pub note_editing: Option<String>,
    /// The open note shows its text formatted; Edit switches to the text box.
    pub note_preview: bool,
    pub note_editor: Entity<TextareaState>,
    pub note_title_input: Entity<InputState>,
    /// (title, content) waiting to be applied to the note editor in render.
    pub note_pending: Option<(String, String)>,

    // Motes (always-on helpers, our take on ChatGPT's dots)
    pub motes: Value,
    pub motes_loaded: bool,
    /// Throttle + in-flight flag for the background `/api/motes` poll that
    /// drives the working indicator and live job activity.
    pub motes_poll_at: Option<Instant>,
    pub motes_polling: bool,
    /// Three-dot "Mote menu" popover open on the Motes page.
    pub mote_menu_open: bool,
    /// Id of the mote shown on the Motes page.
    pub mote_selected: Option<String>,
    pub mote_name_input: Entity<InputState>,
    pub mote_focus_input: Entity<TextareaState>,
    pub mote_message_input: Entity<InputState>,
    /// (name, focus) waiting to be applied to the inputs in render.
    pub mote_form_pending: Option<(String, String)>,
    pub mote_saving: bool,
    pub mote_error: Option<String>,
    /// Mote bound to the conversation currently being read/sent.
    pub mote_session: Option<String>,
    /// Mote for the message being sent right now (from the Motes page).
    pub pending_mote_id: Option<String>,
    /// Files attached to the message being written.
    pub attachments: Vec<crate::attach::Attachment>,
    /// True while the native attach picker is open.
    pub attachment_picking: bool,
    /// True while OS files are dragged over the window (shows the drop layer).
    pub file_drag_over: bool,
    /// Last observed message-list scroll offset, to resync follow on scrollbar drags.
    pub last_scroll_y: f32,
    /// iMessage-like "Edit mote" sheet on the Motes page.
    pub mote_profile_open: bool,
    /// Scroll state for the Motes conversation thread.
    pub mote_thread_scroll: ScrollHandle,
    /// "New chat" was pressed on the Motes page: the next message starts a
    /// fresh conversation instead of continuing the linked one.
    pub mote_fresh_chat: bool,
    /// Text to put back in the Motes composer when a steer missed its run.
    pub mote_resend_text: Option<String>,
    /// Selected mote party (group chat of several motes). When set, the Motes
    /// page shows that party instead of the selected single mote.
    pub party_selected: Option<String>,
    /// Party bound to the conversation currently being read/sent.
    pub party_session: Option<String>,
    /// Party for the message being sent right now (from the Motes page).
    pub pending_party_id: Option<String>,
    /// Party editor sheet ("New party" / "Edit party") on the Motes page.
    pub party_editor_open: bool,
    pub party_editing_id: Option<String>,
    pub party_name_input: Entity<InputState>,
    pub party_members_selected: Vec<String>,
    pub party_error: Option<String>,
    pub party_saving: bool,
    /// (name, selected member ids) to apply to the party editor inputs.
    pub party_form_pending: Option<(String, Vec<String>)>,
    /// Party id to select once the next MotesLoaded payload arrives.
    pub pending_party_select: Option<String>,
    /// Mote id to select once the next MotesLoaded payload arrives.
    pub pending_mote_select: Option<String>,
    /// Highlighted row in the Motes composer's @mention suggestion popup.
    pub mote_mention_index: usize,
    /// Set after Escape closes the @mention popup until the text changes.
    pub mote_mention_dismissed: bool,
    /// One-shot timer that repaints after the thinking-reveal grace period.
    pub thinking_reveal_task: Option<Task<()>>,
    /// Files the agent made: which exist, and the pictures fetched for the chat.
    pub files: crate::files::FilesState,

    // Settings forms
    pub settings_tab: SettingsTab,
    /// Polls desktop-control and Chrome status while Computer access is open.
    pub(crate) computer_poll: Option<Task<()>>,
    /// Meetings page refresh; keeps running while a meeting records.
    pub(crate) meetings_poll: Option<Task<()>>,
    pub(crate) finance_poll: Option<Task<()>>,
    /// The group chat being refreshed while its crew reply, and its timer.
    pub(crate) group_poll: Option<(String, Task<()>)>,
    /// Mail page refresh while it is open.
    pub(crate) mail_poll: Option<Task<()>>,
    /// The microphone while a meeting records (kept on the main thread).
    pub(crate) meeting_recorder: Option<crate::dictation::Recorder>,
    /// Refreshes servers and app connections while Connectors is open.
    /// Search pause and pack progress while Skills is open.
    pub(crate) skills_poll: Option<Task<()>>,
    pub(crate) connectors_poll: Option<Task<()>>,
    pub key_openai: Entity<InputState>,
    pub key_anthropic: Entity<InputState>,
    pub key_router: Entity<InputState>,
    pub cm_name: Entity<InputState>,
    pub cm_model_id: Entity<InputState>,
    pub cm_credential: Entity<InputState>,
    pub cm_base_url: Entity<InputState>,
    pub cm_api_key: Entity<InputState>,
    pub catalog: Vec<Value>,
    pub catalog_loaded: bool,
    pub profile_name_input: Entity<InputState>,
    pub profile_work_input: Entity<InputState>,
    pub profile_about_input: Entity<InputState>,
    pub profile_style_input: Entity<InputState>,
    pub profile_pending: Option<Value>,
    pub settings_busy: bool,
    pub settings_error: Option<String>,
    /// Set when sign-in worked but the hosted models could not be set up.
    pub cloud_sync_error: Option<String>,
    /// Full-screen profile picture crop editor state (set after choosing an image).
    pub avatar_crop: Option<AvatarCropState>,
    /// Image chosen in the background avatar picker, applied on the next render.
    pub pending_avatar_pick: Option<PathBuf>,
    pub avatar_zoom_slider: Entity<SliderState>,
    pub wallpaper: crate::wallpaper::State,
    pub own_color_pickers: Option<crate::ui::settings::appearance::Pickers>,

    pub toast: Option<(String, Instant)>,
}

impl Root {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let paths = BackendPaths::resolve();
        let data_dir = paths.data_dir.clone();
        let prefs_path = prefs_path(&data_dir);
        let prefs = Prefs::load(&prefs_path);
        let sidebar_open = prefs.sidebar_open;

        // Start the sidecar supervisor inside the tokio runtime, then create clients.
        let backend = {
            let _guard = runtime().enter();
            Backend::start()
        };
        let api = Api::new(backend.base_url(), backend.token());
        crate::crash::set_target(&backend.base_url(), &backend.token());
        let cloud = CloudApi::new();
        let (tx, rx) = async_channel::unbounded();
        #[cfg(target_os = "windows")]
        let parent_hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            window.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get() as isize),
                _ => None,
            })
        };
        #[cfg(not(target_os = "windows"))]
        let parent_hwnd = None;
        let webview_dir = BackendPaths::resolve().data_dir.join("artifact-webviews");
        let artifact_webviews = crate::ui::webview::ArtifactWebviews::new(parent_hwnd, webview_dir, tx.clone());

        // Text inputs.
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("What paperwork can I take off your plate?")
                .auto_grow(1, 10)
        });
        let edit_input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 10));
        let edit_sub = cx.subscribe_in(&edit_input, window, Root::on_edit_event);
        let notes_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search chats…"));
        let key_openai = cx.new(|cx| InputState::new(window, cx).placeholder("sk-…").masked(true));
        let key_anthropic = cx.new(|cx| InputState::new(window, cx).placeholder("sk-ant-…").masked(true));
        let key_router = cx.new(|cx| InputState::new(window, cx).placeholder("zwork_…").masked(true));
        let cm_name = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. GPT-5 mini"));
        let cm_model_id = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. gpt-5-mini"));
        let cm_credential = cx.new(|cx| InputState::new(window, cx).placeholder("openai").default_value("openai"));
        let cm_base_url = cx.new(|cx| InputState::new(window, cx).placeholder("https://api.openai.com/v1 (optional)"));
        let cm_api_key = cx.new(|cx| InputState::new(window, cx).placeholder("API key (saved for this provider)").masked(true));
        let note_title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Note title"));
        let profile_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("What should zWork call you?"));
        let profile_work_input = cx.new(|cx| InputState::new(window, cx).placeholder("What do you do?"));
        let profile_about_input = cx.new(|cx| InputState::new(window, cx).placeholder("Anything else zWork should know about you?"));
        let profile_style_input = cx.new(|cx| InputState::new(window, cx).placeholder("How should replies sound? e.g. short and direct"));
        let schedule_title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Task name (e.g. Weekly invoice summary)"));
        let schedule_prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Look through the emails I got since yesterday.\nList the ones that need a reply and what they need.")
                .auto_grow(4, 8)
        });
        let schedule_time_input = cx.new(|cx| InputState::new(window, cx).placeholder("09:00").default_value("09:00"));
        let project_instr_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("What zWork should always know or do in this project's chats")
                .auto_grow(4, 10)
        });
        let schedule_interval_input = cx.new(|cx| InputState::new(window, cx).placeholder("Minutes").default_value("60"));
        let chat_title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Chat title"));
        let chat_question_input = cx.new(|cx| InputState::new(window, cx).placeholder("Other — type your own answer…"));
        let chat_gate_input = cx.new(|cx| InputState::new(window, cx).placeholder("Tell zWork what to do instead…"));
        let note_editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Decisions, follow-ups, who said what…")
                .auto_grow(6, 40)
        });
        let palette_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search your chats, or go to a page"));
        let home_ask_input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask zWork anything"));
        let sched_describe_input = cx.new(|cx| InputState::new(window, cx).placeholder("Describe a task, like listing my unpaid invoices every Monday"));
        let pilot_input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask where something is"));
        let pilot_sub = cx.subscribe(&pilot_input, |this: &mut Root, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => this.pilot_start(cx),
            _ => cx.notify(),
        });
        // Quick control from any app; its window closes with this one.
        if let Some(keys) = crate::ui::pilot::register_shortcut(cx) {
            cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
                while keys.recv().await.is_ok() {
                    if this.update(cx, |r, cx| r.pilot_toggle(cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        let close_pilot = cx.on_release(|this, cx| this.pilot_shutdown(cx));
        let project_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("2026 tax return"));
        let project_desc_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Collect receipts and fill in the forms before April 15")
                .auto_grow(2, 6)
        });
        let mote_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Name your mote"));
        let mote_focus_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("What should it keep an eye on? Goals, routines, how it should help…")
                .auto_grow(2, 6)
        });
        let mote_message_input = cx.new(|cx| InputState::new(window, cx).placeholder("Message your mote…"));
        let party_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Party name (optional)"));
        let effort_index = ["low", "medium", "high", "xhigh", "max"]
            .iter()
            .position(|e| *e == prefs.effort)
            .unwrap_or(2) as f32;
        let effort_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(4.0)
                .step(1.0)
                .default_value(effort_index)
        });

        let avatar_zoom_slider = cx.new(|_| {
            SliderState::new()
                .min(1.0)
                .max(3.0)
                .step(0.01)
                .default_value(1.0)
        });

        let focus_handle = cx.focus_handle();
        // Before the quit handler below: notes need the backend that one stops.
        // Closing the window drops this view first, hence both.
        let quit_notes = cx.on_app_quit(|this, _cx| {
            this.notes_save_on_quit();
            async {}
        });
        let close_notes = cx.on_release(|this, _cx| this.notes_save_on_quit());
        let palette = Palette::light();
        let quit_backend = backend.clone();
        // On the app, not on this view: closing the window drops the view before
        // the quit handlers run. Blocks on purpose: GPUI gives the returned future
        // 200 ms, too short to save replies and stop the backend, which would
        // then outlive the app.
        App::on_app_quit(cx, move |_cx| {
            runtime().block_on(quit_backend.shutdown());
            async {}
        })
        .detach();

        // Composer Enter submits; Shift+Enter inserts a newline (handled by the textarea).
        let composer_sub = cx.subscribe_in(&composer, window, Root::on_composer_event);
        let chat_title_sub = cx.subscribe_in(&chat_title_input, window, Root::on_chat_title_event);
        let chat_question_sub = cx.subscribe_in(&chat_question_input, window, Root::on_chat_question_event);
        let chat_gate_sub = cx.subscribe_in(&chat_gate_input, window, Root::on_chat_gate_event);
        let palette_sub = cx.subscribe_in(&palette_input, window, Root::on_palette_event);
        let sched_describe_sub = cx.subscribe_in(&sched_describe_input, window, |this: &mut Root, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => this.describe_task(window, cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        });
        let home_ask_sub = cx.subscribe_in(&home_ask_input, window, |this: &mut Root, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => this.send_home_ask(window, cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        });
        let project_name_sub = cx.subscribe_in(&project_name_input, window, Root::on_project_name_event);
        let sched_interval_sub = cx.subscribe_in(&schedule_interval_input, window, Root::on_redraw_event);
        let sched_time_sub = cx.subscribe_in(&schedule_time_input, window, Root::on_redraw_event);
        let mote_message_sub = cx.subscribe_in(&mote_message_input, window, Root::on_mote_message_event);
        let effort_slider_sub = cx.subscribe(&effort_slider, Root::on_effort_slider_event);
        let avatar_zoom_sub = cx.subscribe(&avatar_zoom_slider, Root::on_avatar_zoom_event);
        // Clicking outside the app window (deactivating it) dismisses any open
        // model / effort / composer popover, like a native dropdown.
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.dismiss_composer_menus(cx);
            }
        });

        // Leaving a page can take the focused field with it. Shortcuts only reach
        // the app while something in it has focus, so hand focus back to the root.
        let focus_lost_sub = cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus_handle, cx));

        let mut root = Root {
            backend,
            api: api.clone(),
            cloud,
            tx,
            rx,
            _events_task: None,
            _tick_task: None,
            _subs: vec![
                // The computer switched between light and dark while zWork is open.
                cx.observe_window_appearance(window, |this, _w, cx| {
                    if this.prefs.theme == "system" {
                        this.apply_theme(cx);
                    }
                }),
                quit_notes,
                close_notes,
                pilot_sub,
                close_pilot,
                focus_lost_sub,
                composer_sub,
                edit_sub,
                chat_title_sub,
                chat_question_sub,
                chat_gate_sub,
                home_ask_sub,
                sched_describe_sub,
                project_name_sub,
                sched_interval_sub,
                sched_time_sub,
                palette_sub,
                mote_message_sub,
                effort_slider_sub,
                avatar_zoom_sub,
                activation_sub,
            ],
            prefs,
            prefs_path,
            palette,
            focus_handle,
            screen: Screen::Boot,
            view: View::Chat,
            boot_error: None,
            backend_ready: false,
            offline: false,
            local_mode: false,
            start_logged: false,
            user: None,
            auth_busy: false,
            auth_error: None,
            account_delete: AccountDelete::No,
            onboard_job: None,
            settings: Value::Null,
            providers: Value::Null,
            me: Value::Null,
            onboard: Value::Null,
            usage: Value::Null,
            analytics: Value::Null,
            analytics_loaded: false,
            analytics_failed: false,
            usage_loaded: false,
            usage_failed: false,
            usage_range_days: 7,
            chat_summaries: Vec::new(),
            finished_notices: std::collections::HashSet::new(),
            pending_notification_open: None,
            chats: HashMap::new(),
            chat_aliases: HashMap::new(),
            active_chat_id: None,
            sidebar_open,
            composer,
            slash_commands: slash::items(&[]),
            slash_open: false,
            slash_matches: Vec::new(),
            slash_index: 0,
            slash_start: 0,
            slash_end: 0,
            slash_query: String::new(),
            model: String::new(),
            show_model_picker: false,
            model_connect_open: false,
            effort_menu_open: false,
            effort_slider,
            placeholder_synced: String::new(),
            account_menu_open: false,
            stream_tasks: HashMap::new(),
            streaming_keys: HashSet::new(),
            stream_seq: HashMap::new(),
            stop_wanted: HashSet::new(),
            scroll: ScrollHandle::default(),
            stream_follow: true,
            sidebar_scroll: ScrollHandle::default(),
            sidebar_project_scroll: ScrollHandle::default(),
            editing_gate: false,
            landing_exiting: false,
            landing_task: None,
            hover_msg: None,
            editing_msg: None,
            edit_input,
            fork_split: None,
            fork_merge: None,
            fork_pending: None,
            fork_split_done: false,
            fork_seq: 0,
            fork_task: None,
            copied: None,
            pressed_btn: None,
            artifact_open: None,
            artifact_previews: HashMap::new(),
            artifact_preview_pending: std::cell::RefCell::new(std::collections::HashSet::new()),
            artifact_build_written: std::cell::RefCell::new(std::collections::HashMap::new()),
            artifact_webviews,
            artifact_seq: 0,
            preset_menu_open: false,
            crew_menu_open: false,
            crew_members: Vec::new(),
            crew_selected_id: None,
            voice_listening: false,
            voice_into_mote: false,
            pending_mote_set: None,
            voice_glow: false,
            voice_writing: false,
            voice_note: None,
            mic_menu_open: false,
            mic_devices: Vec::new(),
            mic_default_name: None,
            voice_lead: String::new(),
            voice_seq: 0,
            voice_recorder: None,
            pending_composer_set: None,
            home_ask_arrived: None,
            pending_composer_focus: true,
            drafts: HashMap::new(),
            draft_for: String::new(),
            composer_voice_task: None,
            globe_linger: None,
            globe_linger_seq: 0,
            globe_linger_task: None,
            todo_collapsed: None,
            todo_collapsed_chat: None,
            chat_title_input,
            chat_renaming: false,
            chat_title_hover: false,
            chat_export_open: false,
            chat_versions_open: false,
            chat_branches: None,
            chat_question_input,
            chat_gate_input,
            today: Value::Null,
            inbox: Value::Null,
            schedules: Value::Null,
            notes: Vec::new(),
            projects: Value::Null,
            project_modal_open: false,
            shortcuts_open: false,
            lightbox: None,
            confirm: None,
            confirm_notice: false,
            confirm_also: None,
            pilot: Default::default(),
            pilot_input,
            pilot_stop_focus: cx.focus_handle(),
            open_menu: None,
            settings_from: (View::Chat, None),
            notes_failed: false,
            active_project: None,
            sidebar_project: None,
            palette_open: false,
            palette_index: 0,
            palette_input,
            palette_scroll: ScrollHandle::new(),
            project_name_input,
            project_desc_input,
            project_creating: false,
            project_error: None,
            today_failed: false,
            home_ask_input,
            sched_describe_input,
            inbox_loaded: false,
            inbox_failed: false,
            schedules_failed: false,
            schedules_loaded: false,
            notes_loaded: false,
            projects_loaded: false,
            notes_query: String::new(),
            notes_query_input,
            schedule_title_input,
            schedule_prompt_input,
            schedule_interval_input,
            schedule_time_input,
            sched_form: None,
            project_edit_id: None,
            project_instr_input,
            project_instr_orig: None,
            project_instr_pending: None,
            note_editing: None,
            note_preview: false,
            note_editor,
            note_title_input,
            note_pending: None,
            motes: Value::Null,
            motes_loaded: false,
            motes_poll_at: None,
            motes_polling: false,
            mote_menu_open: false,
            mote_selected: None,
            mote_name_input,
            mote_focus_input,
            mote_message_input,
            mote_form_pending: None,
            mote_saving: false,
            mote_error: None,
            mote_session: None,
            pending_mote_id: None,
            attachments: Vec::new(),
            attachment_picking: false,
            file_drag_over: false,
            last_scroll_y: 0.0,
            mote_profile_open: false,
            mote_thread_scroll: ScrollHandle::default(),
            mote_fresh_chat: false,
            mote_resend_text: None,
            party_selected: None,
            party_session: None,
            pending_party_id: None,
            party_editor_open: false,
            party_editing_id: None,
            party_name_input,
            party_members_selected: Vec::new(),
            party_error: None,
            party_saving: false,
            party_form_pending: None,
            pending_party_select: None,
            pending_mote_select: None,
            mote_mention_index: 0,
            mote_mention_dismissed: false,
            thinking_reveal_task: None,
            files: Default::default(),
            settings_tab: SettingsTab::General,
            computer_poll: None,
            meetings_poll: None,
            finance_poll: None,
            group_poll: None,
            mail_poll: None,
            meeting_recorder: None,
            connectors_poll: None,
            skills_poll: None,
            key_openai,
            key_anthropic,
            key_router,
            cm_name,
            cm_model_id,
            cm_credential,
            cm_base_url,
            cm_api_key,
            catalog: Vec::new(),
            catalog_loaded: false,
            profile_name_input,
            profile_work_input,
            profile_about_input,
            profile_style_input,
            profile_pending: None,
            settings_busy: false,
            settings_error: None,
            cloud_sync_error: None,
            avatar_crop: None,
            pending_avatar_pick: None,
            avatar_zoom_slider,
            wallpaper: Default::default(),
            own_color_pickers: None,
            toast: None,
        };
        root.apply_theme(cx);
        root.spawn_event_loop(cx);
        root.spawn_tick(cx);
        root.spawn_boot();
        root
    }

    fn spawn_event_loop(&mut self, cx: &mut Context<Self>) {
        let rx = self.rx.clone();
        let task = cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            while let Ok(evt) = rx.recv().await {
                let res = this.update(cx, |root, cx| {
                    root.handle_event(evt, cx);
                    cx.notify();
                });
                if res.is_err() {
                    break;
                }
            }
        });
        self._events_task = Some(task);
    }

    fn spawn_tick(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let res = this.update(cx, |root, cx| {
                if root.view == View::Motes && crate::ui::motes::face_tick() {
                    cx.notify();
                }
                root.scheduled_tick(cx);
                if let Some((_, at)) = &root.toast {
                    if at.elapsed() > Duration::from_secs(5) {
                        root.toast = None;
                        cx.notify();
                    }
                }
                if let Some((_, at)) = &root.copied {
                    if at.elapsed() > Duration::from_millis(1600) {
                        root.copied = None;
                        cx.notify();
                    }
                }
                // Keep the Motes working indicator, jobs and job updates fresh
                // while the app is open (background jobs run without touching
                // the page). Cheap local GET, throttled and never overlapping.
                if root.motes_loaded && !root.motes_polling {
                    let due = root
                        .motes_poll_at
                        .map_or(true, |t| t.elapsed() >= Duration::from_millis(1500));
                    if due {
                        root.motes_poll_at = Some(Instant::now());
                        root.motes_polling = true;
                        let api = root.api.clone();
                        let tx = root.tx.clone();
                        runtime().spawn(async move {
                            let r = api.list_motes().await.map_err(|e| api_error_text(&e));
                            let _ = tx.send(AppEvent::MotesPolled(r)).await;
                        });
                    }
                }
                if root.has_active_stream() {
                    cx.notify();
                }
            });
            if res.is_err() {
                break;
            }
        });
        self._tick_task = Some(task);
    }

    /// "Reconnect" and "Try again": start the backend now instead of waiting for the next automatic try.
    pub(crate) fn reconnect(&self) {
        let backend = self.backend.clone();
        runtime().spawn(async move { backend.ensure().await });
    }

    pub(crate) fn spawn_boot(&self) {
        let backend = self.backend.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let mut healthy = false;
            for _ in 0..80 {
                if backend.health().await == Health::Healthy {
                    healthy = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            crate::backend::log_start(&backend, "backend answered");
            let _ = tx
                .send(AppEvent::BackendReady {
                    healthy,
                    crashed: backend.crashed(),
                    detail: crate::backend::resolve_backend_bin().map(|p| p.display().to_string()),
                })
                .await;
        });
    }

    fn spawn_session_check(&self) {
        let cloud = self.cloud.clone();
        let token = self.prefs.cloud_token.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            if token.trim().is_empty() {
                let _ = tx.send(AppEvent::SessionChecked { session: SavedSession::None, token }).await;
                return;
            }
            let mut told = false;
            loop {
                let session = SavedSession::from_answer(cloud.session(&token).await);
                let unknown = matches!(session, SavedSession::Unknown);
                // Offline: start with what is saved, and ask again until there is an answer.
                if !(unknown && told) && tx.send(AppEvent::SessionChecked { session, token: token.clone() }).await.is_err() {
                    return;
                }
                if !unknown {
                    return;
                }
                told = true;
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    }

    pub(crate) fn spawn_bootstrap(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let (settings, providers, chats, onboard, me) = tokio::join!(
                api.settings(),
                api.providers(),
                api.list_chats(),
                api.onboard_status(),
                api.me(),
            );
            let _ = tx
                .send(AppEvent::Boot {
                    settings: settings.map_err(|e| api_error_text(&e)),
                    providers: providers.map_err(|e| api_error_text(&e)),
                    chats: chats.map_err(|e| api_error_text(&e)),
                    onboard: onboard.map_err(|e| api_error_text(&e)),
                    me: me.map_err(|e| api_error_text(&e)),
                })
                .await;
            // Sidebar supports: unread badge + Projects list.
            if let Ok(v) = api.list_inbox().await {
                let _ = tx.send(AppEvent::InboxLoaded(Ok(v))).await;
            }
            if let Ok(v) = api.list_projects().await {
                let _ = tx.send(AppEvent::ProjectsLoaded(Ok(v))).await;
            }
            if let Ok(v) = api.list_motes().await {
                let _ = tx.send(AppEvent::MotesLoaded(Ok(v))).await;
            }
            if let Ok(v) = api.get("/api/crew").await {
                let _ = tx.send(AppEvent::CrewLoaded(v)).await;
            }
            crate::ui::views::group::load_rooms(&api).await;
            if let Ok(v) = api.commands().await {
                let _ = tx.send(AppEvent::CommandsLoaded(Ok(v))).await;
            }
        });
    }

    pub(crate) fn spawn_refresh_chats(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            if let Ok(v) = api.list_chats().await {
                if let Some(arr) = v.get("chats").and_then(Value::as_array) {
                    let _ = tx.send(AppEvent::ChatsList(arr.clone())).await;
                }
            }
        });
    }

    /// After `organize_chats` changes chat folders, reload both the chat list
    /// (for project tags) and the sidebar's Projects list.
    pub(crate) fn spawn_refresh_organization(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let (chats, projects) = tokio::join!(api.list_chats(), api.list_projects());
            if let Ok(v) = chats {
                if let Some(arr) = v.get("chats").and_then(Value::as_array) {
                    let _ = tx.send(AppEvent::ChatsList(arr.clone())).await;
                }
            }
            if let Ok(v) = projects {
                let _ = tx.send(AppEvent::ProjectsLoaded(Ok(v))).await;
            }
        });
    }

    /// Push the signed-in cloud session into the local engine settings:
    /// the router bearer token, base URL, tier, hosted model lineup, and a
    /// default model if there is none. Failure shows a banner with a retry.
    fn spawn_cloud_sync(&mut self, token: String, user: &Value) {
        if token.trim().is_empty() {
            return;
        }
        self.cloud_sync_error = None;
        let tier = user.get("tier").and_then(Value::as_str).unwrap_or("free").to_string();
        let team = team_models(user);
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            match run_cloud_sync(&api, &token, &tier, &team).await {
                Ok((settings, providers)) => {
                    let _ = tx
                        .send(AppEvent::SettingsUpdated { settings: Ok(settings), providers: Ok(providers), note: None })
                        .await;
                }
                Err(_) => {
                    let _ = tx.send(AppEvent::CloudSyncFailed).await;
                }
            }
        });
    }

    /// "Try again" on the cloud setup banner.
    pub fn retry_cloud_sync(&mut self, cx: &mut Context<Self>) {
        let user = self.user.clone().unwrap_or(Value::Null);
        let token = self.prefs.cloud_token.clone();
        self.spawn_cloud_sync(token, &user);
        cx.notify();
    }

    /// Fetch the signed-in user's cloud plan usage for the Usage page.
    pub(crate) fn spawn_analytics(&self) {
        let token = self.prefs.cloud_token.clone();
        if token.is_empty() {
            return;
        }
        let cloud = self.cloud.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            use crate::cloud_auth::cloud_error_text;
            let r = cloud
                .analytics_summary(&token)
                .await
                .map_err(|e| cloud_error_text(&e));
            let _ = tx.send(AppEvent::AnalyticsLoaded(r)).await;
        });
    }

    pub(crate) fn retry_analytics(&mut self, cx: &mut Context<Self>) {
        self.analytics = Value::Null;
        self.analytics_loaded = false;
        self.analytics_failed = false;
        self.spawn_analytics();
        cx.notify();
    }

    pub(crate) fn retry_usage(&mut self, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        self.usage_loaded = false;
        self.usage_failed = false;
        runtime().spawn(async move {
            let r = api.usage_month().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::UsageLoaded(r)).await;
        });
        cx.notify();
    }

    pub(crate) fn spawn_load_view(&mut self, view: View, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        match view {
            View::Today => {
                // What is due today, and with it the day's meetings.
                self.spawn_load_view(View::Scheduled, cx);
                // What waits for you.
                runtime().spawn(async move {
                    if let Ok(v) = api.list_inbox().await {
                        let _ = tx.send(AppEvent::InboxLoaded(Ok(v))).await;
                    }
                });
                self.widgets_open(cx);
            }
            View::Inbox => {
                runtime().spawn(async move {
                    let r = api.list_inbox().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::InboxLoaded(r)).await;
                    // Task names say where each message came from.
                    if let Ok(v) = api.list_schedules().await {
                        let _ = tx.send(AppEvent::SchedulesLoaded(Ok(v))).await;
                    }
                });
            }
            View::Scheduled => {
                runtime().spawn(async move {
                    let r = api.list_schedules().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::SchedulesLoaded(r)).await;
                });
                self.week_open(cx);
            }
            View::Notes => {
                let q = self.notes_query.clone();
                runtime().spawn(async move {
                    let r = api.list_notes(&q).await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::NotesLoaded(r)).await;
                });
            }
            View::Projects => {
                runtime().spawn(async move {
                    let r = api.list_projects().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::ProjectsLoaded(r)).await;
                });
            }
            View::Motes => {
                runtime().spawn(async move {
                    let r = api.list_motes().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::MotesLoaded(r)).await;
                });
            }
            View::Settings => {
                self.usage_loaded = false;
                self.usage_failed = false;
                self.analytics_loaded = false;
                self.analytics_failed = false;
                self.analytics = Value::Null;
                self.spawn_analytics();
                let api2 = self.api.clone();
                let tx2 = self.tx.clone();
                runtime().spawn(async move {
                    let (sets, provs, usage, catalog) = tokio::join!(api2.settings(), api2.providers(), api2.usage_month(), api2.provider_catalog());
                    if let (Ok(s), Ok(p)) = (sets, provs) {
                        let _ = tx2.send(AppEvent::SettingsUpdated { settings: Ok(s), providers: Ok(p), note: None }).await;
                    }
                    let _ = tx2.send(AppEvent::UsageLoaded(usage.map_err(|e| api_error_text(&e)))).await;
                    let _ = tx2.send(AppEvent::CatalogLoaded(catalog.map_err(|e| api_error_text(&e)))).await;
                });
            }
            View::Meetings => self.meetings_open(cx),
            View::Mail => self.mail_open(cx),
            View::Finance => self.finance_open(cx),
            View::Crew => self.crew_open(cx),
            View::Chat => {}
        }
        let _ = cx;
    }

    // --- event handling ---

    pub fn handle_event(&mut self, evt: AppEvent, cx: &mut Context<Self>) {
        match evt {
            AppEvent::BackendReady { healthy, crashed, detail } => {
                let first = !self.backend_ready;
                self.backend_ready = healthy;
                self.offline = !healthy;
                if !healthy {
                    self.boot_error = Some(match detail {
                        None => "A part of zWork is missing. Install zWork again to fix this. Your chats and files stay on this computer.".into(),
                        Some(_) if crashed => "zWork's helper program stopped unexpectedly. Trying to start it again…".into(),
                        Some(p) => format!("zWork couldn't start its helper program.\nIt is here: {p}"),
                    });
                } else {
                    self.boot_error = None;
                    self.spawn_session_check();
                    self.notes_restore_unsaved(cx);
                    if first {
                        runtime().spawn(self.backend.clone().watch(self.tx.clone()));
                    }
                }
            }
            AppEvent::BackendUp(up) => {
                self.backend_ready = up;
                self.offline = !up;
                if up {
                    self.spawn_bootstrap();
                    self.spawn_load_view(self.view, cx);
                    // A chat that couldn't be opened meanwhile opens now.
                    let active = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k));
                    if let Some(key) = active.filter(|k| self.chats.get(k).is_some_and(|c| !c.loaded)) {
                        self.load_chat(&key);
                    }
                    self.notes_save_now(cx);
                }
            }
            // Signed out or in as someone else since the question was asked.
            AppEvent::SessionChecked { token, .. } if token != self.prefs.cloud_token => {}
            AppEvent::SessionChecked { session, .. } => match session {
                SavedSession::Valid(user) => {
                    self.user = Some(user.clone());
                    self.analytics = Value::Null;
                    self.analytics_loaded = false;
                    self.analytics_failed = false;
                    let token = self.prefs.cloud_token.clone();
                    self.spawn_cloud_sync(token, &user);
                    self.prefs.cloud_user = Some(user);
                    self.prefs.save(&self.prefs_path);
                    self.local_mode = false;
                    self.spawn_bootstrap();
                }
                SavedSession::Unknown => {
                    self.user = self.prefs.cloud_user.clone();
                    self.local_mode = false;
                    self.spawn_bootstrap();
                }
                SavedSession::Refused(_) | SavedSession::None => {
                    if let SavedSession::Refused(msg) = &session {
                        self.prefs.cloud_token.clear();
                        self.prefs.cloud_user = None;
                        self.prefs.save(&self.prefs_path);
                        self.user = None;
                        self.auth_error = Some(format!("Your session expired. Sign in again. ({msg})"));
                    }
                    if self.prefs.local_mode {
                        self.auth_error = None;
                        self.local_mode = true;
                        self.spawn_bootstrap();
                    } else {
                        self.screen = Screen::Login;
                    }
                }
            },
            AppEvent::Boot { settings, providers, chats, onboard, me } => {
                match settings {
                    Ok(v) => self.settings = v,
                    Err(e) => self.toast(format!("Settings: {e}")),
                }
                match providers {
                    Ok(v) => self.providers = v,
                    Err(e) => self.toast(format!("Models: {e}")),
                }
                if let Ok(v) = me {
                    self.me = v;
                }
                if let Ok(v) = chats {
                    self.set_chat_summaries(v.get("chats").and_then(Value::as_array).cloned().unwrap_or_default());
                }
                if let Ok(v) = onboard {
                    self.onboard = v;
                }
                self.profile_pending = Some(self.settings.clone());
                self.sync_model_choice();
                let completed = self.onboard.get("completed").and_then(Value::as_bool).unwrap_or(false);
                if !completed && !self.prefs.onboarding_done && !self.local_mode {
                    self.screen = Screen::Onboarding;
                } else {
                    self.screen = Screen::Main;
                    if completed {
                        self.prefs.onboarding_done = true;
                        self.prefs.save(&self.prefs_path);
                    }
                }
                self.apply_theme(cx);
            }
            AppEvent::AuthSuccess { token, user } => {
                self.auth_busy = false;
                self.account_delete = AccountDelete::No;
                self.auth_error = None;
                self.analytics = Value::Null;
                self.analytics_loaded = false;
                self.analytics_failed = false;
                self.spawn_cloud_sync(token.clone(), &user);
                self.prefs.cloud_token = token;
                self.prefs.cloud_user = Some(user.clone());
                self.prefs.local_mode = false;
                self.prefs.save(&self.prefs_path);
                self.user = Some(user);
                self.local_mode = false;
                self.spawn_bootstrap();
            }
            AppEvent::Pilot { seq, ev } => self.pilot_event(seq, ev, cx),
            AppEvent::TeamNoticeSaved { id, user } => match user {
                Err(e) => self.toast(e),
                Ok(mut user) => {
                    if let Some(o) = user.as_object_mut() {
                        o.insert("team_accepted".into(), Value::Bool(true)); // what the cloud just saved
                        self.user = Some(user.clone());
                        self.prefs.cloud_user = Some(user);
                        self.prefs.save(&self.prefs_path);
                        self.set_default_model(&id, cx);
                    }
                }
            },
            AppEvent::AuthError(e) => {
                self.auth_busy = false;
                self.auth_error = Some(e);
            }
            AppEvent::AccountDeleted(gone) => {
                self.account_delete = if gone { AccountDelete::Done } else { AccountDelete::Failed };
                if gone {
                    self.sign_out(cx);
                }
                cx.notify();
            }
            AppEvent::SignedOut => {
                // The next account may not be on the team.
                let api = self.api.clone();
                runtime().spawn(async move {
                    if let Err(err) = sync_team_models(&api, &[]).await {
                        eprintln!("team models: {err}");
                    }
                });
                self.prefs.cloud_token.clear();
                self.prefs.cloud_user = None;
                self.prefs.local_mode = false;
                self.prefs.save(&self.prefs_path);
                self.user = None;
                self.local_mode = false;
                self.cloud_sync_error = None;
                self.analytics = Value::Null;
                self.analytics_loaded = false;
                self.analytics_failed = false;
                self.chats.clear();
                self.chat_summaries.clear();
                self.active_chat_id = None;
                self.drafts.clear();
                self.attachments.clear();
                self.pending_composer_set = Some(String::new());
                self.screen = Screen::Login;
                self.auth_error = None;
            }
            AppEvent::Stream { key, event } => {
                let key = self.resolve_chat_key(&key);
                let ty = s(&event, "type");
                if let Some(seq) = event.get("seq").and_then(Value::as_i64) {
                    self.stream_seq.insert(key.clone(), seq);
                }
                if ty == "chats_organized" {
                    // The model just moved chats into projects: reload both
                    // right away, before the final reply lands.
                    self.spawn_refresh_organization();
                    cx.notify();
                } else if ty == "chat" {
                    let new_id = s(&event, "id");
                    let title = s(&event, "title");
                    if !new_id.is_empty() && !new_id.starts_with("tmp_") {
                        self.rekey_chat(&key, &new_id, &title, cx);
                        self.home_ask_arrived = self.chats.get(&new_id).and_then(|c| c.last_send.clone()).map(|(text, _)| text);
                        if self.stop_wanted.remove(&key) {
                            if let Some(handle) = self.stream_tasks.remove(&new_id) {
                                handle.abort();
                            }
                            self.tell_backend_to_stop(new_id, Vec::new());
                        }
                    }
                } else if !self.streaming_keys.contains(&key) {
                    // Stopped: a piece of the reply that was still on its way must not start it again.
                } else {
                    if let Some(chat) = self.chats.get_mut(&key) {
                        chat.apply_event(&event);
                        if ty == "permission" {
                            self.allow_file_changes(&key);
                        }
                    }
                    if let Some(chat) = self.chats.get_mut(&key) {
                        // A steered message that has just rotated into the run is
                        // no longer waiting in the queue.
                        if ty == "user_message" && !chat.queued.is_empty() {
                            chat.queued.remove(0);
                        }
                    }
                    // Only auto-scroll while the user is looking at the chat
                    // this event belongs to; background streams must not yank
                    // whatever chat is on screen.
                    let viewing = (self.view == View::Chat || self.view == View::Motes)
                        && self
                            .active_chat_id
                            .as_deref()
                            .map(|a| self.resolve_chat_key(a))
                            == Some(key.clone());
                    if self.stream_follow
                        && viewing
                        && matches!(
                            ty.as_str(),
                            "delta" | "thinking_delta" | "artifact_build" | "tool_use" | "tool_start" | "tool_result" | "tool_progress" | "activity" | "done" | "end" | "card" | "user_message"
                        )
                    {
                        self.scroll.scroll_to_bottom();
                        if self.view == View::Motes {
                            self.mote_thread_scroll.scroll_to_bottom();
                        }
                    }
                }
            }
            AppEvent::StreamClosed { key, error } => {
                let key = self.resolve_chat_key(&key);
                let had_error = error.is_some();
                self.stop_wanted.remove(&key);
                let mut waiting = Vec::new();
                if let Some(chat) = self.chats.get_mut(&key) {
                    waiting = chat.cut_short();
                    if let Some(err) = error {
                        if chat.error.is_none() {
                            chat.error = Some(err.clone());
                        }
                        if let Some(msg) = chat.messages.last_mut() {
                            if msg.role == crate::model::Role::Assistant && msg.error.is_none() {
                                msg.error = Some(err);
                            }
                        }
                    }
                }
                // The connection is gone, so nobody will answer these.
                if had_error {
                    self.give_back(&key, &waiting);
                }
                self.streaming_keys.remove(&key);
                self.stream_tasks.remove(&key);
                // Reply finished: the spinning globe settles into its resting frame.
                self.start_globe_linger(&key, cx);
                self.spawn_refresh_chats();
                // Background completion notice: if the reply finished while the
                // user was in another chat or on another page (or on the Motes
                // page for a regular chat), leave a small static dot on that
                // chat row — and on Motes when it's a mote's conversation.
                let on_screen = (self.view == View::Chat || self.view == View::Motes)
                    && self
                        .active_chat_id
                        .as_deref()
                        .map(|a| self.resolve_chat_key(a))
                        == Some(key.clone());
                if on_screen || had_error {
                    self.finished_notices.remove(&key);
                } else {
                    self.finished_notices.insert(key.clone());
                    if self.prefs.notifications {
                        self.send_finished_notification(&key);
                    }
                }
                // Keep the mote's / party's linked chat + activity in step after a chat.
                if self.mote_session.is_some() || self.party_session.is_some() {
                    let api = self.api.clone();
                    let tx = self.tx.clone();
                    runtime().spawn(async move {
                        if let Ok(v) = api.list_motes().await {
                            let _ = tx.send(AppEvent::MotesLoaded(Ok(v))).await;
                        }
                    });
                }
            }
            AppEvent::ArtifactsChanged => {
                cx.notify();
            }
            AppEvent::NotificationClicked { chat_id, is_mote } => {
                self.pending_notification_open = Some((chat_id, is_mote));
                cx.notify();
            }
            AppEvent::CommandsLoaded(result) => {
                if let Ok(v) = result {
                    let arr = v.get("commands").and_then(Value::as_array).cloned().unwrap_or_default();
                    self.slash_commands = slash::items(&arr);
                    if self.slash_open {
                        self.refresh_slash_menu(cx);
                    }
                }
            }
            AppEvent::ArtifactPreview { key, result, theme } => {
                // A theme switch clears pending work; ignore a screenshot that
                // was rendered for the previous theme.
                if theme != crate::ui::artifact::page_theme_css() {
                    cx.notify();
                    return;
                }
                self.artifact_preview_pending.borrow_mut().remove(&key);
                let state = match result {
                    Ok((path, ratio)) => ArtifactPreview::Ready(path, ratio),
                    Err(err) => ArtifactPreview::Failed(err),
                };
                // Bound the in-memory preview map; cards re-request lazily if
                // an old preview gets evicted.
                if self.artifact_previews.len() > 40 && !self.artifact_previews.contains_key(&key) {
                    self.artifact_previews.clear();
                }
                self.artifact_previews.insert(key, state);
                cx.notify();
            }
            AppEvent::ChatLoaded { key, chat } if crate::ui::views::crew::answer_error(&chat).is_some() => {
                let error = crate::ui::views::crew::answer_error(&chat).unwrap_or_default();
                self.handle_event(AppEvent::ChatLoadFailed { key, error }, cx);
            }
            AppEvent::ChatLoaded { key, chat } => {
                crate::ui::views::group::note_live(&key, &chat);
                let mut ui = UiChat::from_json(&chat);
                let old = self.chats.get(&key);
                ui.last_send = old.and_then(|c| c.last_send.clone());
                let opening = old.is_some_and(|c| c.loading);
                let group_busy = crate::ui::views::crew_extras::is_shared(&ui) || (!ui.crew_ids.is_empty() && crate::ui::views::crew::group_busy(&chat));
                // If the chat was deleted while loading, ignore.
                let here = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)).as_deref() == Some(key.as_str());
                // The list can be behind (the Chrome panel answers in the same chats), so the model
                // that comes with the chat counts, unless one was picked while it loaded.
                if let Some(picked) = old.map(|c| c.model.clone()).filter(|m| opening && !m.is_empty()) {
                    ui.model = picked;
                }
                if let Some(c) = self.chat_summaries.iter_mut().find(|c| c.id == key) {
                    c.model.clone_from(&ui.model);
                }
                self.chats.insert(key.clone(), ui);
                if opening && here {
                    self.model = self.chat_model(&key);
                }
                self.pending_composer_focus |= opening && here && self.view == View::Chat && !self.palette_open;
                if group_busy && here && self.view == View::Chat {
                    self.group_watch(key.clone(), cx);
                }
                // Its reply is still being written: follow it from where the saved text ends.
                if chat.get("running").and_then(Value::as_bool) == Some(true) && !group_busy && !self.streaming_keys.contains(&key) {
                    let after = chat.get("live_after").and_then(Value::as_i64).unwrap_or(-1);
                    self.attach_stream(&key, key.clone(), after);
                }
                if self.view == View::Motes && self.active_chat_id.as_deref() == Some(key.as_str()) {
                    self.mote_thread_scroll.scroll_to_bottom();
                }
                // A chat opens on its newest message.
                if here && self.view == View::Chat && self.stream_follow {
                    self.scroll.scroll_to_bottom();
                }
            }
            AppEvent::ChatLoadFailed { key, error } => {
                if let Some(chat) = self.chats.get_mut(&key) {
                    chat.loading = false;
                    chat.error = Some(error);
                }
            }
            AppEvent::ChatsList(arr) => {
                self.set_chat_summaries(arr);
            }
            AppEvent::ChatForked { seq, result } => {
                if seq != self.fork_seq {
                    // A newer fork superseded this response.
                } else {
                    match result {
                        Ok(v) if v.get("success").and_then(Value::as_bool) != Some(false) => {
                            let chat_val = v.get("chat").cloned().unwrap_or(Value::Null);
                            let id = chat_val.get("id").and_then(Value::as_str).unwrap_or("");
                            if id.is_empty() {
                                self.abort_fork(Some("Couldn't fork this chat.".into()), cx);
                            } else {
                                self.fork_pending = Some(chat_val);
                                self.maybe_commit_fork(seq, cx);
                            }
                        }
                        Ok(v) => {
                            let msg = v
                                .get("error")
                                .and_then(Value::as_str)
                                .filter(|e| !e.is_empty())
                                .unwrap_or("Couldn't fork this chat.")
                                .to_string();
                            self.abort_fork(Some(msg), cx);
                        }
                        Err(e) => self.abort_fork(Some(format!("Couldn't fork this chat: {e}")), cx),
                    }
                }
            }
            AppEvent::ChatDeleted { id } => {
                self.chats.remove(&id);
                self.drafts.remove(&id);
                self.chat_summaries.retain(|c| c.id != id);
                if self.active_chat_id.as_deref() == Some(id.as_str()) {
                    self.active_chat_id = None;
                    self.model = self.chat_model("");
                }
            }
            AppEvent::ChatMoved { id, project_id } => {
                // The next message sends the chat's project along, so it must know the new one.
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.project_id = project_id.clone();
                }
                self.spawn_refresh_organization();
                cx.notify();
            }
            AppEvent::SettingsUpdated { settings, providers, note } => {
                self.settings_busy = false;
                match (settings, providers) {
                    (Ok(s), Ok(p)) => {
                        self.settings = s;
                        self.providers = p;
                        self.sync_model_choice();
                        if let Some(n) = note {
                            self.toast(n);
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => {
                        self.settings_error = Some(e);
                    }
                }
            }
            AppEvent::CloudSyncFailed => {
                // A late failure after signing out has nothing to retry.
                if !self.prefs.cloud_token.is_empty() {
                    self.cloud_sync_error =
                        Some("Signed in, but zWork couldn't set up your models. Check your connection and try again.".into());
                }
            }
            AppEvent::Onboarded => {
                self.prefs.onboarding_done = true;
                self.prefs.save(&self.prefs_path);
                self.screen = Screen::Main;
                self.view = View::Chat;
                // What they'd like to hand off is ready to send.
                if let Some(request) = self.onboard_job.take().as_deref().and_then(crate::ui::auth::job_request) {
                    self.pending_composer_set = Some(request.into());
                }
            }
            AppEvent::Toast(msg) => self.toast(msg),
            AppEvent::PrepDone(r) => self.today_prep_done(r, cx),
            AppEvent::TodayLoaded(r) => {
                self.today_failed = r.is_err();
                if let Ok(v) = r {
                    self.today = v;
                }
            }
            AppEvent::InboxLoaded(r) => {
                self.inbox_loaded = true;
                // The page says so itself, and keeps what it already had.
                self.inbox_failed = r.is_err();
                if let Ok(v) = r {
                    self.inbox = v;
                }
                self.inbox_arrived(cx);
            }
            AppEvent::SchedulesLoaded(r) => {
                self.schedules_loaded = true;
                self.schedules_failed = r.is_err();
                if let Ok(v) = r {
                    self.schedules = v;
                }
            }
            AppEvent::ScheduleSaved(r) => {
                match r {
                    Ok(()) => self.sched_form = None,
                    Err(e) => {
                        if let Some(f) = self.sched_form.as_mut() {
                            f.busy = false;
                            f.error = Some(e);
                        }
                    }
                }
                cx.notify();
            }
            AppEvent::ProjectSaved(r) => {
                self.project_creating = false;
                match r {
                    Ok(msg) => {
                        self.project_modal_open = false;
                        self.project_edit_id = None;
                        self.project_error = None;
                        if !msg.is_empty() {
                            self.toast(msg);
                        }
                        self.spawn_refresh_organization();
                        if let Some(id) = self.active_project.clone() {
                            self.load_project_extras(id, cx);
                        }
                    }
                    Err(e) => self.project_error = Some(e),
                }
                cx.notify();
            }
            AppEvent::ProjectContextLoaded { id, content } => {
                if self.project_edit_id.as_deref() == Some(id.as_str()) {
                    self.project_instr_orig = Some(content.clone());
                    self.project_instr_pending = Some(content);
                    cx.notify();
                }
            }
            AppEvent::NotesLoaded(r) => {
                self.notes_loaded = true;
                self.notes_failed = r.is_err();
                match r {
                    Ok(v) => {
                        self.notes = v.get("notes").and_then(Value::as_array).cloned().unwrap_or_default();
                    }
                    // The page says so, with a way to try again.
                    Err(e) => eprintln!("notes: {e}"),
                }
            }
            AppEvent::NoteLoaded { id, result } => match result {
                Ok(v) => {
                    if let Some(note) = v.get("note") {
                        let title = s(note, "title");
                        let content = {
                            let body = s(note, "body");
                            if body.is_empty() { s(note, "content") } else { body }
                        };
                        self.note_show(id, (title, content), cx);
                    } else if let Some(err) = v.get("error").and_then(Value::as_str) {
                        self.toast(format!("Note: {err}"));
                    }
                }
                Err(e) => self.toast(format!("Note: {e}")),
            },
            AppEvent::NoteSaved { id, saved_as } => self.note_saved(id, saved_as, cx),
            AppEvent::ProjectsLoaded(r) => {
                self.projects_loaded = true;
                match r {
                    Ok(v) => self.projects = v,
                    Err(e) => self.toast(format!("Projects: {e}")),
                }
            }
            AppEvent::MotesLoaded(r) => {
                let was_loaded = self.motes_loaded;
                self.motes_loaded = true;
                self.mote_saving = false;
                self.party_saving = false;
                match r {
                    Ok(v) => {
                        let motes = v.get("motes").and_then(Value::as_array).cloned().unwrap_or_default();
                        let parties = v.get("parties").and_then(Value::as_array).cloned().unwrap_or_default();
                        if let Some(want) = self.pending_party_select.take() {
                            if parties.iter().any(|p| p.get("id").and_then(Value::as_str) == Some(want.as_str())) {
                                self.party_selected = Some(want);
                                self.mote_fresh_chat = false;
                            }
                        }
                        if let Some(want) = self.pending_mote_select.take() {
                            if motes.iter().any(|m| m.get("id").and_then(Value::as_str) == Some(want.as_str())) {
                                self.mote_selected = Some(want);
                                self.party_selected = None;
                                self.mote_fresh_chat = false;
                            }
                        }
                        if self
                            .party_selected
                            .as_deref()
                            .is_some_and(|id| !parties.iter().any(|p| p.get("id").and_then(Value::as_str) == Some(id)))
                        {
                            self.party_selected = None;
                        }
                        let valid_selected = self
                            .mote_selected
                            .as_deref()
                            .is_some_and(|id| motes.iter().any(|m| m.get("id").and_then(Value::as_str) == Some(id)));
                        if !valid_selected {
                            self.mote_selected = motes
                                .first()
                                .and_then(|m| m.get("id"))
                                .and_then(Value::as_str)
                                .map(str::to_string);
                        }
                        if (was_loaded || !valid_selected) && self.party_selected.is_none() {
                            let selected = self.mote_selected.clone();
                            if let Some(m) = motes
                                .iter()
                                .find(|m| m.get("id").and_then(Value::as_str) == selected.as_deref())
                                .or_else(|| motes.first())
                            {
                                let name = m.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
                                let focus = m.get("instructions").and_then(Value::as_str).unwrap_or("").to_string();
                                self.mote_form_pending = Some((name, focus));
                            }
                        }
                        self.motes = v;
                        self.mote_error = None;
                        if self.view == View::Motes {
                            self.sync_mote_chat(cx);
                        }
                    }
                    Err(e) => {
                        self.mote_error = Some(e.clone());
                        self.toast(format!("Motes: {e}"));
                    }
                }
                cx.notify();
            }
            AppEvent::PartySaved(r) => {
                self.party_saving = false;
                match r {
                    Ok(v) => {
                        if let Some(err) = v.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                            self.party_error = Some(err.to_string());
                        } else {
                            self.party_error = None;
                            self.party_editor_open = false;
                            if let Some(pid) = v
                                .get("party")
                                .and_then(|p| p.get("id"))
                                .and_then(Value::as_str)
                                .map(str::to_string)
                            {
                                self.pending_party_select = Some(pid);
                            }
                            let api = self.api.clone();
                            let tx = self.tx.clone();
                            runtime().spawn(async move {
                                let r = api.list_motes().await.map_err(|e| api_error_text(&e));
                                let _ = tx.send(AppEvent::MotesLoaded(r)).await;
                            });
                        }
                    }
                    Err(e) => {
                        self.party_error = Some(e.clone());
                        self.toast(format!("Party: {e}"));
                    }
                }
                cx.notify();
            }
            AppEvent::PartyDeleted(r) => {
                match r {
                    Ok(v) => {
                        if let Some(err) = v.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                            self.toast(format!("Party: {err}"));
                        } else {
                            self.party_editor_open = false;
                            self.party_editing_id = None;
                            self.party_selected = None;
                            self.pending_party_select = None;
                            self.mote_fresh_chat = false;
                            self.toast("Party removed");
                        }
                    }
                    Err(e) => self.toast(format!("Party: {e}")),
                }
                let api = self.api.clone();
                let tx = self.tx.clone();
                runtime().spawn(async move {
                    let r = api.list_motes().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::MotesLoaded(r)).await;
                });
                cx.notify();
            }
            AppEvent::MoteCreated(r) => {
                match r {
                    Ok(v) => {
                        if let Some(err) = v.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                            self.toast(format!("Mote: {err}"));
                        } else {
                            let id = v.get("saved_id").and_then(Value::as_str).unwrap_or("").to_string();
                            if !id.is_empty() {
                                self.pending_mote_select = Some(id);
                            }
                            // Apply the payload like a normal reload, then open the
                            // edit sheet so the new mote can be named and focused.
                            self.handle_event(AppEvent::MotesLoaded(Ok(v)), cx);
                            self.mote_profile_open = true;
                        }
                    }
                    Err(e) => self.toast(format!("Mote: {e}")),
                }
                cx.notify();
            }
            AppEvent::MotesPolled(r) => {
                self.motes_polling = false;
                if let Ok(v) = r {
                    if v.get("motes").and_then(Value::as_array).is_some() && self.motes != v {
                        self.motes = v;
                        cx.notify();
                    }
                }
            }
            AppEvent::MoteQueueSynced { chat_key, items } => {
                let key = self.resolve_chat_key(&chat_key);
                let live = self.streaming_keys.contains(&key);
                // After Stop these are back in the message box, not waiting.
                if let Some(chat) = self.chats.get_mut(&key).filter(|_| live) {
                    chat.queued = items.as_array().cloned().unwrap_or_default();
                }
                cx.notify();
            }
            AppEvent::MoteResendText(text) => {
                if self.mote_resend_text.is_none() {
                    self.mote_resend_text = Some(text);
                }
                self.toast("The reply just finished. Press send to deliver that message.");
                cx.notify();
            }
            AppEvent::AttachAdded(a) => {
                // Fill in the pending chip made when the file was picked.
                match self.all_attachments().find(|x| x.id == a.id) {
                    Some(slot) => *slot = a,
                    None => {} // removed while it was being read
                }
                cx.notify();
            }
            AppEvent::AttachUploaded { id, result } => {
                match result {
                    Ok(path) => {
                        if let Some(a) = self.all_attachments().find(|a| a.id == id) {
                            a.path = Some(path);
                        }
                    }
                    Err(msg) => {
                        self.attachments.retain(|a| a.id != id);
                        self.drafts.values_mut().for_each(|(_, files)| files.retain(|a| a.id != id));
                        self.toast(&msg);
                    }
                }
                cx.notify();
            }
            AppEvent::ChatBranches { key, result } => {
                self.chat_branches = Some((key, result));
                cx.notify();
            }
            AppEvent::ComposerRestore { key, text } => {
                let key = self.resolve_chat_key(&key);
                if key == self.resolve_chat_key(&self.draft_for) {
                    let draft = self.typed(cx);
                    self.pending_composer_set = Some(crate::model::add_to_draft(&draft, &text));
                } else {
                    // Another chat is open now: it waits in the chat it was written for.
                    let (draft, _) = self.drafts.entry(key).or_default();
                    *draft = crate::model::add_to_draft(draft, &text);
                }
                cx.notify();
            }
            AppEvent::ProjectCreated(r) => {
                self.project_creating = false;
                match r {
                    Ok(v) => {
                        if let Some(err) = v.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                            self.project_error = Some(err.to_string());
                        } else {
                            self.project_modal_open = false;
                            self.project_error = None;
                            if let Some(project) = v.get("project").cloned() {
                                if let Some(arr) = self.projects.get_mut("projects").and_then(Value::as_array_mut) {
                                    arr.insert(0, project);
                                } else {
                                    self.projects = json!({ "projects": [project] });
                                }
                                self.projects_loaded = true;
                            }
                            // Re-sync with the backend list in the background.
                            let api = self.api.clone();
                            let tx = self.tx.clone();
                            runtime().spawn(async move {
                                let r = api.list_projects().await.map_err(|e| api_error_text(&e));
                                let _ = tx.send(AppEvent::ProjectsLoaded(r)).await;
                            });
                        }
                    }
                    Err(e) => self.project_error = Some(e),
                }
                cx.notify();
            }
            AppEvent::DictationPartial { seq, text } => {
                if seq == self.voice_seq && self.voice_listening && !self.voice_writing {
                    self.set_voice_text(format!("{}{}", self.voice_lead, text.trim()));
                    cx.notify();
                }
            }
            AppEvent::DictationNote { seq, note } => {
                if seq == self.voice_seq && self.voice_writing {
                    self.voice_note = note;
                    cx.notify();
                }
            }
            AppEvent::DictationDone { seq, lead, result } => {
                if seq != self.voice_seq {
                    // A newer recording (or cancel) superseded this pass.
                } else {
                    self.voice_writing = false;
                    self.voice_note = None;
                    self.placeholder_synced.clear();
                    match result {
                        Ok(text) if !text.trim().is_empty() => {
                            self.set_voice_text(format!("{lead}{}", text.trim()));
                        }
                        Ok(_) => {}
                        Err(e) => self.toast(e),
                    }
                    cx.notify();
                }
            }
            AppEvent::UsageLoaded(r) => {
                self.usage_loaded = true;
                match r {
                    Ok(v) => {
                        self.usage_failed = false;
                        self.usage = v;
                    }
                    Err(_) => {
                        self.usage_failed = true;
                    }
                }
            }
            AppEvent::AnalyticsLoaded(r) => {
                self.analytics_loaded = true;
                match r {
                    Ok(v) => {
                        self.analytics_failed = false;
                        self.analytics = v;
                    }
                    Err(_) => {
                        self.analytics_failed = true;
                    }
                }
            }
            AppEvent::CatalogLoaded(r) => {
                self.catalog_loaded = true;
                if let Ok(v) = r {
                    self.catalog = v.get("providers").and_then(Value::as_array).cloned().unwrap_or_default();
                }
            }
            AppEvent::ChatDetailForAction(_) => {}
            AppEvent::CrewLoaded(v) => {
                self.crew_members = v
                    .as_array()
                    .cloned()
                    .or_else(|| v.get("crew").and_then(Value::as_array).cloned())
                    .unwrap_or_default();
                if let Some(id) = &self.crew_selected_id {
                    let exists = self
                        .crew_members
                        .iter()
                        .any(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()));
                    if !exists || self.crew_members.is_empty() {
                        self.crew_selected_id = None;
                    }
                }
                if self.crew_members.is_empty() {
                    self.crew_menu_open = false;
                }
            }
        }
        let _ = cx;
    }

    pub fn resolve_chat_key(&self, key: &str) -> String {
        let mut k = key.to_string();
        for _ in 0..4 {
            match self.chat_aliases.get(&k) {
                Some(next) if next != &k => k = next.clone(),
                _ => break,
            }
        }
        k
    }

    fn rekey_chat(&mut self, old_key: &str, new_id: &str, title: &str, _cx: &mut Context<Self>) {
        if old_key == new_id {
            if let Some(chat) = self.chats.get_mut(new_id) {
                if !title.is_empty() && (chat.title.is_empty() || chat.title == "New chat") {
                    chat.title = title.to_string();
                }
            }
            return;
        }
        if let Some(mut chat) = self.chats.remove(old_key) {
            chat.server_id = Some(new_id.to_string());
            if !title.is_empty() {
                chat.title = title.to_string();
            }
            chat.id = new_id.to_string();
            self.chats.insert(new_id.to_string(), chat);
        }
        self.chat_aliases.insert(old_key.to_string(), new_id.to_string());
        if let Some(draft) = self.drafts.remove(old_key) {
            self.drafts.insert(new_id.to_string(), draft);
        }
        if self.active_chat_id.as_deref() == Some(old_key) {
            self.active_chat_id = Some(new_id.to_string());
        }
        if self.streaming_keys.remove(old_key) {
            self.streaming_keys.insert(new_id.to_string());
        }
        if let Some(handle) = self.stream_tasks.remove(old_key) {
            self.stream_tasks.insert(new_id.to_string(), handle);
        }
        // An artifact opened while the chat was still temporary follows the
        // chat to its permanent id (its card/preview key is prefixed by chat key).
        if let Some(open) = self.artifact_open.as_mut() {
            if open.chat_key == old_key {
                let old_art_key = open.key.clone();
                open.chat_key = new_id.to_string();
                if let Some(rest) = old_art_key.strip_prefix(&format!("{old_key}:")) {
                    open.key = format!("{new_id}:{rest}");
                }
                if let Some(state) = self.artifact_previews.remove(&old_art_key) {
                    self.artifact_previews.insert(open.key.clone(), state);
                }
            }
        }
        self.spawn_refresh_chats();
    }

    pub fn has_active_stream(&self) -> bool {
        !self.streaming_keys.is_empty()
    }

    /// True when this chat (by id or alias) is receiving a reply right now.
    pub fn is_chat_streaming(&self, chat_id: &str) -> bool {
        self.streaming_keys.contains(&self.resolve_chat_key(chat_id))
    }

    /// True when the chat shown in the main pane is streaming.
    pub fn active_chat_streaming(&self) -> bool {
        self.active_chat_id
            .as_deref()
            .is_some_and(|k| self.is_chat_streaming(k))
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let dark = match self.prefs.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.prefs.theme == "system" && system_prefers_dark(cx),
        };
        self.palette = crate::appearance::palette(&self.prefs.scheme, &self.prefs.own_colors, dark);
        self.wallpaper.base = Some(self.palette);
        crate::ui::artifact::set_page_theme(&self.palette);
        let dark = self.palette.is_dark;
        // Static previews are rendered per theme (see `render_preview_png`);
        // drop the old theme's screenshots so inline cards + the panel request
        // fresh ones. Live WebView2 artifacts update in place.
        self.artifact_previews.clear();
        self.artifact_preview_pending.borrow_mut().clear();
        Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
        let theme = Theme::global_mut(cx);
        theme.font_family = "Inter".into();
        theme.mono_font_family = "Consolas".into();
        theme.font_size = px(14.);
        theme.mono_font_size = px(12.5);
        crate::ui::settings::appearance::paint_kit(theme, &self.palette);
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: &str, cx: &mut Context<Self>) {
        self.prefs.theme = theme.to_string();
        self.prefs.save(&self.prefs_path);
        self.apply_theme(cx);
    }

    pub fn sync_model_choice(&mut self) {
        let models = self.models();
        let ids: Vec<String> = models.iter().filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string)).collect();
        if ids.contains(&self.model) {
            return;
        }
        let preferred = [
            self.prefs.model.clone(),
            s(&self.providers, "default_model"),
            s(&self.settings, "default_model"),
        ]
        .into_iter()
        .find(|m| !m.is_empty() && ids.contains(m));
        self.model = preferred.or_else(|| ids.first().cloned()).unwrap_or_default();
    }

    /// The model a chat goes on with: the one last used in it, while it can still be used.
    /// Otherwise, and in a new chat, the last one picked.
    fn chat_model(&self, id: &str) -> String {
        let own = self
            .chat_summaries
            .iter()
            .find(|c| c.id == id)
            .map(|c| &c.model)
            .or_else(|| self.chats.get(id).map(|c| &c.model));
        let tier = self.user.as_ref().and_then(|u| u.get("tier")).and_then(Value::as_str);
        own.filter(|m| can_use_model(m, &self.models(), tier)).unwrap_or(&self.prefs.model).clone()
    }

    pub fn models(&self) -> Vec<Value> {
        self.providers.get("models").and_then(Value::as_array).cloned().unwrap_or_default()
    }

    pub fn current_model_name(&self) -> String {
        if self.model.is_empty() {
            return if self.models().is_empty() { "No models".into() } else { "Choose model".into() };
        }
        self.models()
            .iter()
            .find(|m| m.get("id").and_then(Value::as_str) == Some(self.model.as_str()))
            .and_then(|m| m.get("name").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| self.model.clone())
    }

    /// Label shown in the composer's model trigger. Hosted zWork is the default
    /// display when no real configured model is selected (upstream hosted lineup).
    pub fn composer_model_display_name(&self) -> String {
        let hosted = self.model.starts_with("zwork-");
        if !self.model.is_empty() && !hosted {
            if let Some(name) = self
                .models()
                .iter()
                .find(|m| m.get("id").and_then(Value::as_str) == Some(self.model.as_str()))
                .and_then(|m| m.get("name").and_then(Value::as_str))
                .map(str::trim)
                .filter(|n| !n.is_empty())
            {
                return name.to_string();
            }
        }
        if self.model == "zwork-apex" {
            "Apex".into()
        } else if self.model == "zwork-free" {
            "zWork free".into()
        } else {
            "zWork".into()
        }
    }

    /// Brand mark for the active model (e.g. the blue DeepSeek whale), if any.
    pub fn composer_model_brand(&self) -> Option<&'static str> {
        if self.model.is_empty() || self.model.starts_with("zwork-") {
            return None;
        }
        let models = self.models();
        let cred = models
            .iter()
            .find(|m| m.get("id").and_then(Value::as_str) == Some(self.model.as_str()))
            .and_then(|m| m.get("credential").and_then(Value::as_str))
            .unwrap_or("");
        crate::ui::widgets::model_brand(&self.model, cred)
    }

    /// Close any open popover/menu (composer popovers, header dropdowns, account menu).
    pub fn dismiss_composer_menus(&mut self, cx: &mut Context<Self>) {
        if self.preset_menu_open
            || self.crew_menu_open
            || self.show_model_picker
            || self.effort_menu_open
            || self.mic_menu_open
            || self.chat_export_open
            || self.chat_versions_open
            || self.account_menu_open
            || self.slash_open
            || self.group_menu_open()
        {
            self.preset_menu_open = false;
            self.crew_menu_open = false;
            self.show_model_picker = false;
            self.effort_menu_open = false;
            self.mic_menu_open = false;
            self.chat_export_open = false;
            self.chat_versions_open = false;
            self.account_menu_open = false;
            self.group_menu_close();
            self.slash_close_state();
            cx.notify();
        }
    }

    /// Escape: closes what is on top (a question, a menu, a dialog), and with nothing left
    /// to close it leaves Settings.
    pub(crate) fn close_on_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lightbox.is_some() {
            self.close_lightbox(window, cx);
        } else if self.confirm.take().is_some() {
            cx.notify();
        } else if self.open_menu.is_some() {
            self.close_menu(window, cx);
        } else if self.shortcuts_open {
            self.shortcuts_open = false;
            cx.notify();
        } else if self.report_close(cx) {
        } else if self.sched_form.is_some() {
            self.close_schedule_form(cx);
        } else if self.project_modal_open {
            self.close_new_project(cx);
        } else if self.crew_stage_escape(cx) {
        } else if self.mote_menu_open {
            // Before, Esc left Motes' menu and sheets up and the next click only dismissed them.
            self.mote_menu_open = false;
            cx.notify();
        } else if self.mote_profile_open || self.party_editor_open {
            // In a field Esc only leaves it, as in Settings, so unsaved edits stay.
            if window.context_stack().iter().any(|c| c.contains("Input")) {
                window.focus(&self.focus_handle, cx);
            } else {
                self.mote_profile_open = false;
                self.party_editor_open = false;
                cx.notify();
            }
        } else if self.view == View::Settings
            && !(self.account_menu_open || self.model_connect_open || self.avatar_crop.is_some() || self.palette_open)
        {
            // In a text field Escape only leaves the field, so nothing typed gets lost.
            if window.context_stack().iter().any(|c| c.contains("Input")) {
                window.focus(&self.focus_handle, cx);
            } else {
                self.leave_settings(window, cx);
            }
        } else {
            self.dismiss_composer_menus(cx);
        }
    }

    pub(crate) fn slash_close_state(&mut self) {
        self.slash_open = false;
        self.slash_matches.clear();
        self.slash_index = 0;
        self.slash_start = 0;
        self.slash_end = 0;
        self.slash_query.clear();
    }

    /// Recomputes the `/` completion menu from the composer draft + caret.
    /// Called on every text change and focus.
    pub fn refresh_slash_menu(&mut self, cx: &mut Context<Self>) {
        let (value, cursor) = {
            let state = self.composer.read(cx);
            (state.value().to_string(), state.cursor())
        };
        if self.active_chat_streaming() {
            if self.slash_open {
                self.slash_close_state();
                cx.notify();
            }
            return;
        }
        if let Some((start, end, query)) = slash::find_trigger(&value, cursor) {
            let matches = slash::filter(&self.slash_commands, &query);
            if matches.is_empty() {
                self.slash_close_state();
            } else {
                let query_changed = !self.slash_open || self.slash_query != query;
                self.slash_open = true;
                self.slash_start = start;
                self.slash_end = end;
                self.slash_query = query;
                self.slash_matches = matches;
                if query_changed {
                    self.slash_index = 0;
                } else {
                    self.slash_index = self.slash_index.min(self.slash_matches.len().saturating_sub(1));
                }
            }
        } else {
            self.slash_close_state();
        }
        cx.notify();
    }

    /// Inserts the active slash item (template body, or `/command ` for a
    /// command/skill) replacing the `/query` token, then keeps focus in the
    /// composer with the caret after the insertion.
    pub fn slash_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.slash_open || self.slash_matches.is_empty() {
            return;
        }
        let idx = self.slash_index.min(self.slash_matches.len() - 1);
        let item = self.slash_matches[idx].clone();
        let value = self.composer.read(cx).value().to_string();
        let (next, caret) = slash::apply_selection(&value, self.slash_start, self.slash_end, &item.insert_text());
        self.slash_close_state();
        self.composer.update(cx, |state, cx| {
            state.set_value(next, window, cx);
            state.set_selected_range(caret..caret, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// Keyboard handling while the slash menu is open (see `composer_menu_keys`,
    /// which keeps arrows/Enter/Tab/Esc from the textarea). Returns true when the key was consumed.
    pub fn slash_handle_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.slash_open {
            return false;
        }
        match key {
            "down" => {
                if !self.slash_matches.is_empty() {
                    self.slash_index = (self.slash_index + 1).min(self.slash_matches.len() - 1);
                    cx.notify();
                }
                true
            }
            "up" => {
                if !self.slash_matches.is_empty() {
                    self.slash_index = self.slash_index.saturating_sub(1);
                    cx.notify();
                }
                true
            }
            "escape" => {
                self.slash_close_state();
                cx.notify();
                true
            }
            "tab" => {
                self.slash_accept(window, cx);
                true
            }
            "enter" => {
                // Typing a full command name and pressing Enter runs it right
                // away (e.g. `/sort-my-chats`); partial names, other items and
                // templates complete first so arguments/edits can follow.
                let exact_command = self
                    .slash_matches
                    .get(self.slash_index.min(self.slash_matches.len().saturating_sub(1)))
                    .is_some_and(|it| it.kind.is_command() && it.trigger.eq_ignore_ascii_case(self.slash_query.trim()));
                self.slash_accept(window, cx);
                if exact_command {
                    self.send_message(window, cx);
                }
                true
            }
            _ => false,
        }
    }

    /// Open one composer menu (preset / crew / model) and close the others.
    pub fn composer_toggle_menu(&mut self, menu: &str, cx: &mut Context<Self>) {
        let open = match menu {
            "preset" => !self.preset_menu_open,
            "crew" => !self.crew_menu_open,
            "model" => !self.show_model_picker,
            "effort" => !self.effort_menu_open,
            _ => false,
        };
        self.preset_menu_open = menu == "preset" && open;
        self.crew_menu_open = menu == "crew" && open;
        self.show_model_picker = menu == "model" && open;
        self.effort_menu_open = menu == "effort" && open;
        self.mic_menu_open = false;
        self.chat_export_open = false;
        self.chat_versions_open = false;
        self.slash_close_state();
        cx.notify();
    }

    /// Shows/hides the microphone picker and refreshes the available devices.
    pub fn composer_toggle_mic_menu(&mut self, cx: &mut Context<Self>) {
        self.mic_menu_open = !self.mic_menu_open;
        if self.mic_menu_open {
            self.mic_devices = crate::dictation::input_devices();
            self.mic_default_name = crate::dictation::default_input_name();
            self.preset_menu_open = false;
            self.crew_menu_open = false;
            self.show_model_picker = false;
        }
        cx.notify();
    }

    /// Picks the dictation microphone (None = system default) and persists it.
    pub fn composer_select_microphone(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        self.prefs.microphone = device.unwrap_or_default();
        self.prefs.save(&self.prefs_path);
        self.mic_menu_open = false;
        cx.notify();
    }

    /// Pick (or clear) the crew member for upcoming messages.
    pub fn composer_select_crew(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.crew_selected_id = id.filter(|s| !s.is_empty());
        self.crew_menu_open = false;
        cx.notify();
    }

    /// Mic button: tap to start recording from the default microphone, tap Done
    /// to stop and transcribe locally. Ignored while the model is writing.
    pub fn composer_toggle_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_voice(false, window, cx);
    }

    /// The Motes box's mic: the same dictation, written into that box.
    pub fn mote_toggle_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_voice(true, window, cx);
    }

    fn toggle_voice(&mut self, into_mote: bool, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self.voice_listening || self.voice_writing;
        // The other box is recording: its own button stops it.
        if busy && self.voice_into_mote != into_mote {
            return;
        }
        if !busy {
            self.voice_into_mote = into_mote;
        }
        if self.voice_writing {
            return;
        }
        if self.voice_listening {
            self.stop_dictation(cx);
            return;
        }
        self.mic_menu_open = false;
        match crate::dictation::Recorder::start(&self.prefs.microphone) {
            Ok(recorder) => {
                self.start_dictation(recorder, window, cx);
            }
            Err(e) => {
                self.toast(e);
                cx.notify();
            }
        }
    }

    fn start_dictation(&mut self, recorder: crate::dictation::Recorder, window: &mut Window, cx: &mut Context<Self>) {
        self.voice_seq = self.voice_seq.wrapping_add(1);
        let seq = self.voice_seq;
        let tap = recorder.tap();
        self.voice_recorder = Some(recorder);
        let typed = if self.voice_into_mote { self.mote_message_input.read(cx).value() } else { self.composer.read(cx).value() };
        let typed = typed.trim_end().to_string();
        self.voice_lead = if typed.is_empty() { String::new() } else { format!("{typed} ") };
        self.voice_listening = true;
        self.voice_writing = false;
        self.voice_note = None;
        self.voice_glow = true;
        self.placeholder_synced.clear();
        if self.voice_into_mote {
            self.mote_message_input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.focus_composer(window, cx);
        }
        // Warm the local speech model while the person talks (fetch/load once).
        let warm_api = self.api.clone();
        runtime().spawn(async move {
            let _ = warm_api.warm_dictation().await;
        });
        // While talking, every ~1.2s transcribe what's been said so far.
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let mut last_text = String::new();
            loop {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                if !tap.is_active() {
                    break;
                }
                let secs = tap.duration_secs();
                if secs < 0.8 || secs > 28.0 {
                    continue;
                }
                let pcm = tap.pcm16();
                if let Ok(v) = api.transcribe_dictation(&pcm, "en-US").await {
                    if v.get("ok").and_then(Value::as_bool) != Some(true) {
                        continue;
                    }
                    let text = v
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if !tap.is_active() {
                        break;
                    }
                    if !text.is_empty() && text != last_text {
                        last_text = text.clone();
                        let _ = tx.send(AppEvent::DictationPartial { seq, text }).await;
                    }
                }
            }
        });
        cx.notify();
    }

    /// Stops the microphone and runs the final local whisper pass.
    pub fn stop_dictation(&mut self, cx: &mut Context<Self>) {
        if !self.voice_listening {
            return;
        }
        self.voice_listening = false;
        self.voice_note = None;
        self.placeholder_synced.clear();
        let pcm = self.voice_recorder.take().map(|r| r.stop()).unwrap_or_default();
        let seq = self.voice_seq;
        // Fade the aura out over ~300ms after stopping.
        let task = cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |root, cx| {
                if !root.voice_listening {
                    root.voice_glow = false;
                    root.composer_voice_task = None;
                    cx.notify();
                }
            });
        });
        self.composer_voice_task = Some(task);
        // Under a quarter second is a slip of the finger, not speech.
        if pcm.len() < 8_000 {
            self.voice_writing = false;
            cx.notify();
            return;
        }
        self.voice_writing = true;
        let api = self.api.clone();
        let tx = self.tx.clone();
        let lead = self.voice_lead.clone();
        runtime().spawn(async move {
            let result = transcribe_dictation_when_ready(&api, &tx, seq, &pcm).await;
            let _ = tx.send(AppEvent::DictationDone { seq, lead, result }).await;
        });
        cx.notify();
    }

    fn set_voice_text(&mut self, text: String) {
        if self.voice_into_mote {
            self.pending_mote_set = Some(text);
        } else {
            self.pending_composer_set = Some(text);
        }
    }

    /// The main box's listening look, only when the recording is for it.
    pub(crate) fn composer_voice(&self) -> (bool, bool) {
        (self.voice_listening && !self.voice_into_mote, self.voice_writing && !self.voice_into_mote)
    }

    /// Drops an active recording/transcription without inserting text.
    pub fn cancel_dictation(&mut self, cx: &mut Context<Self>) {
        if !self.voice_listening && !self.voice_writing && !self.voice_glow {
            return;
        }
        self.voice_seq = self.voice_seq.wrapping_add(1);
        self.voice_listening = false;
        self.voice_writing = false;
        self.voice_glow = false;
        self.voice_note = None;
        self.voice_recorder.take();
        self.composer_voice_task = None;
        self.pending_mote_set = None;
        self.placeholder_synced.clear();
        cx.notify();
    }

    /// A recording for the Motes box ends when that box goes away or starts over:
    /// nothing would show it, and its words would land in another conversation.
    fn stop_mote_voice(&mut self, cx: &mut Context<Self>) {
        if self.voice_into_mote && (self.voice_listening || self.voice_writing) {
            self.cancel_dictation(cx);
        }
    }

    /// Let the spinning globe settle into its resting frame on the newest
    /// assistant message after a reply ends (see `globe_linger`).
    fn start_globe_linger(&mut self, chat_key: &str, cx: &mut Context<Self>) {
        let Some(idx) = self.chats.get(chat_key).and_then(|c| {
            let idx = c.messages.len().checked_sub(1)?;
            (c.messages.last()?.role == crate::model::Role::Assistant).then_some(idx)
        }) else {
            return;
        };
        self.globe_linger_seq = self.globe_linger_seq.wrapping_add(1);
        let seq = self.globe_linger_seq;
        self.globe_linger = Some((chat_key.to_string(), idx, seq));
        let task = cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            cx.background_executor().timer(Duration::from_millis(340)).await;
            let _ = this.update(cx, |root, cx| {
                if root.globe_linger.as_ref().is_some_and(|(_, _, s)| *s == seq) {
                    root.globe_linger = None;
                    root.globe_linger_task = None;
                    cx.notify();
                }
            });
        });
        self.globe_linger_task = Some(task);
    }

    pub fn set_chat_summaries(&mut self, arr: Vec<Value>) {
        let mut list: Vec<ChatSummaryUi> = arr.iter().map(ChatSummaryUi::from_json).collect();
        // Keep active local placeholder chats (temp ids) visible at the top.
        for (key, chat) in &self.chats {
            if key.starts_with("tmp_") && !list.iter().any(|c| c.id == *key) {
                list.insert(
                    0,
                    ChatSummaryUi {
                        id: key.clone(),
                        title: chat.display_title(),
                        updated_at: chat.updated_at,
                        message_count: chat.messages.len(),
                        model: chat.model.clone(),
                        preview: chat.last_user_message.clone().unwrap_or_default(),
                        project_id: chat.project_id.clone(),
                        ..Default::default()
                    },
                );
            }
        }
        list.retain(|c| c.kind != "automation");
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        // A chat that's open keeps the name the sidebar shows, such as the one
        // zWork gives a new chat after its first reply.
        for c in list.iter().filter(|c| !c.id.starts_with("tmp_")) {
            let key = self.resolve_chat_key(&c.id);
            // The list says "New chat" for a chat the server hasn't named yet; keep ours then.
            if let Some(chat) = self.chats.get_mut(&key).filter(|_| !c.title.trim().is_empty() && c.title != "New chat") {
                chat.title.clone_from(&c.title);
            }
        }
        self.chat_summaries = list;
    }

    // --- UI actions ---

    /// Whose draft the message box holds: a chat, a project's page, or ("") a chat not started yet.
    pub(crate) fn draft_key(&self) -> String {
        match (&self.active_project, &self.active_chat_id) {
            (Some(project), _) if self.view == View::Projects => format!("project:{project}"),
            (_, Some(chat)) => self.resolve_chat_key(chat),
            _ => String::new(),
        }
    }

    /// The message box's text, also before the next frame puts it there.
    pub(crate) fn typed(&mut self, cx: &App) -> String {
        self.pending_composer_set.take().unwrap_or_else(|| self.composer_text(cx))
    }

    /// Puts away what was typed for the chat being left, and brings back what was typed for `to`.
    fn swap_draft(&mut self, to: String, cx: &mut Context<Self>) {
        let from = self.resolve_chat_key(&self.draft_for);
        self.draft_for = to.clone();
        if from == to {
            return;
        }
        self.cancel_dictation(cx);
        self.model = self.chat_model(&to);
        if !self.models().is_empty() {
            self.sync_model_choice();
        }
        let left = (self.typed(cx), std::mem::take(&mut self.attachments));
        if !left.0.trim().is_empty() || !left.1.is_empty() {
            self.drafts.insert(from, left);
        }
        let (text, files) = self.drafts.remove(&to).unwrap_or_default();
        self.pending_composer_set = Some(text);
        self.attachments = files;
    }

    fn all_attachments(&mut self) -> impl Iterator<Item = &mut crate::attach::Attachment> {
        self.attachments.iter_mut().chain(self.drafts.values_mut().flat_map(|(_, files)| files))
    }

    pub fn new_chat(&mut self, cx: &mut Context<Self>) {
        self.stop_party_stream_on_exit(View::Chat, cx);
        self.swap_draft(String::new(), cx);
        self.active_chat_id = None;
        self.artifact_open = None;
        self.artifact_webviews.close_all();
        self.slash_close_state();
        self.view = View::Chat;
        self.show_model_picker = false;
        self.preset_menu_open = false;
        self.crew_menu_open = false;
        self.chat_renaming = false;
        self.chat_export_open = false;
        self.chat_versions_open = false;
        self.chat_title_hover = false;
        self.landing_exiting = false;
        self.landing_task = None;
        self.hover_msg = None;
        self.fork_split = None;
        self.fork_merge = None;
        self.fork_pending = None;
        self.fork_split_done = false;
        self.fork_task = None;
        self.todo_collapsed = None;
        self.todo_collapsed_chat = None;
        self.stream_follow = true;
        self.mote_session = None;
        self.pending_mote_id = None;
        self.party_session = None;
        self.pending_party_id = None;
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        self.mote_fresh_chat = false;
        self.composer.update(cx, |state, cx| {
            let _ = state;
            cx.notify();
        });
        cx.notify();
    }

    /// Matches the original composer placeholder: landing vs an active conversation.
    pub(crate) fn composer_placeholder(&self) -> String {
        match self.open_project_name() {
            Some(name) if self.composer_voice() == (false, false) => format!("Ask anything about {name}"),
            _ => self.chat_placeholder().into(),
        }
    }

    /// The name of the project whose page is showing.
    fn open_project_name(&self) -> Option<String> {
        let id = self.active_project.as_deref().filter(|_| self.view == View::Projects)?;
        let list = self.projects.get("projects").and_then(Value::as_array)?;
        list.iter().find(|p| s(p, "id") == id).map(|p| s(p, "name"))
    }

    fn chat_placeholder(&self) -> &'static str {
        let (listening, writing) = self.composer_voice();
        if listening {
            return "Listening…";
        }
        if writing {
            return "Writing it down…";
        }
        if self.landing_exiting {
            return "What paperwork can I take off your plate?";
        }
        let Some(id) = &self.active_chat_id else {
            return "What paperwork can I take off your plate?";
        };
        match self.chats.get(&self.resolve_chat_key(id)) {
            Some(chat) => {
                if chat.pending_question.is_some() {
                    "Other — type your own answer…"
                } else if crate::ui::views::crew_extras::is_group(chat) {
                    "Message the group, or @name someone"
                } else if chat.loaded || !chat.messages.is_empty() {
                    "Reply to zWork"
                } else {
                    "What paperwork can I take off your plate?"
                }
            }
            None => "What paperwork can I take off your plate?",
        }
    }

    /// True when the chat pane currently shows the centered landing (no conversation yet).
    pub(crate) fn shows_landing(&self) -> bool {
        let Some(id) = &self.active_chat_id else {
            return true;
        };
        match self.chats.get(&self.resolve_chat_key(id)) {
            Some(chat) if chat.loaded || !chat.messages.is_empty() => false,
            Some(chat) if chat.loading || chat.error.is_some() => false,
            _ => true,
        }
    }

    /// Collapses the landing over 400ms, then reveals the conversation underneath.
    pub(crate) fn start_landing_exit(&mut self, cx: &mut Context<Self>) {
        if self.landing_exiting {
            return;
        }
        self.landing_exiting = true;
        self.landing_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(420)).await;
            let _ = this.update(cx, |root, cx| {
                root.landing_exiting = false;
                root.landing_task = None;
                root.stream_follow = true;
                root.scroll.scroll_to_bottom();
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn begin_press(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.pressed_btn.as_deref() != Some(key) {
            self.pressed_btn = Some(key.to_string());
            cx.notify();
        }
    }

    pub fn end_press(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.pressed_btn.as_deref() == Some(key) {
            self.pressed_btn = None;
            cx.notify();
        }
    }

    pub fn set_hover_msg(&mut self, chat_key: &str, idx: usize, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            let next = Some((chat_key.to_string(), idx));
            if self.hover_msg != next {
                self.hover_msg = next;
                cx.notify();
            }
        } else if self.hover_msg.as_ref() == Some(&(chat_key.to_string(), idx)) {
            self.hover_msg = None;
            cx.notify();
        }
    }

    /// Records a short-lived "copied" state for a button key.
    pub fn copy_feedback(&mut self, key: &str, cx: &mut Context<Self>) {
        self.copied = Some((key.to_string(), Instant::now()));
        cx.notify();
    }

    /// Key of the button showing the copied check right now, if any.
    pub fn copied_key(&self) -> Option<&str> {
        self.copied
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_millis(1600))
            .map(|(k, _)| k.as_str())
    }

    pub fn set_preset(&mut self, next: &str, cx: &mut Context<Self>) {
        self.prefs.set_preset(next);
        self.prefs.save(&self.prefs_path);
        self.preset_menu_open = false;
        cx.notify();
    }

    pub fn set_effort(&mut self, effort: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.prefs.effort = effort.to_string();
        self.prefs.save(&self.prefs_path);
        let idx = ["low", "medium", "high", "xhigh", "max"]
            .iter()
            .position(|e| *e == effort)
            .unwrap_or(2) as f32;
        let current = self.effort_slider.read(cx).value().end();
        if (current - idx).abs() > 0.01 {
            self.effort_slider.update(cx, |state, cx| state.set_value(idx, window, cx));
        }
        self.effort_menu_open = false;
        cx.notify();
    }

    fn on_effort_slider_event(
        this: &mut Root,
        _entity: Entity<SliderState>,
        event: &SliderEvent,
        cx: &mut Context<Root>,
    ) {
        let value = match event {
            SliderEvent::Change(v) | SliderEvent::Release(v) => v.end(),
        };
        let idx = (value.round() as usize).min(4);
        let id = ["low", "medium", "high", "xhigh", "max"][idx];
        if this.prefs.effort != id {
            this.prefs.effort = id.to_string();
            this.prefs.save(&this.prefs_path);
        }
        cx.notify();
    }

    pub fn toggle_web_search(&mut self, cx: &mut Context<Self>) {
        self.prefs.web_search = !self.prefs.web_search;
        self.prefs.save(&self.prefs_path);
        cx.notify();
    }

    pub fn toggle_todo_collapsed(&mut self, chat_key: &str, next: bool, cx: &mut Context<Self>) {
        self.todo_collapsed = Some(next);
        self.todo_collapsed_chat = Some(chat_key.to_string());
        cx.notify();
    }

    /// Name of the mote that owns this chat, if any.
    fn mote_name_for_chat(&self, chat_key: &str) -> Option<String> {
        self.motes
            .get("motes")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|m| {
                        m.get("chat_id")
                            .and_then(Value::as_str)
                            .is_some_and(|id| !id.trim().is_empty() && self.resolve_chat_key(id) == chat_key)
                    })
                    .and_then(|m| m.get("name").and_then(Value::as_str))
                    .map(|n| n.trim().to_string())
                    .filter(|n| !n.is_empty())
            })
    }

    /// Fire a desktop notification for a reply that finished in the background.
    fn send_finished_notification(&self, chat_key: &str) {
        #[cfg(target_os = "windows")]
        {
            let is_mote = self.mote_chat_keys().iter().any(|k| k == chat_key);
            let title = if is_mote {
                self.mote_name_for_chat(chat_key).unwrap_or_else(|| "Mote".to_string())
            } else {
                self.chats
                    .get(chat_key)
                    .map(|c| c.title.trim().to_string())
                    .filter(|t| !t.is_empty() && t != "New chat")
                    .or_else(|| {
                        self.chat_summaries
                            .iter()
                            .find(|c| c.id == chat_key)
                            .map(|c| c.title.trim().to_string())
                    })
                    .filter(|t| !t.is_empty() && t != "New chat")
                    .unwrap_or_else(|| "zWork".to_string())
            };
            let reply = self
                .chats
                .get(chat_key)
                .and_then(|c| {
                    c.messages
                        .iter()
                        .rev()
                        .find(|m| m.role == crate::model::Role::Assistant)
                })
                .map(|m| m.text.clone())
                .unwrap_or_default();
            let body = notification_snippet(&reply);
            let chat_id = chat_key.to_string();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                use tauri_winrt_notification::{Duration, Toast};
                use crate::backend::APP_ID;
                ensure_notification_app_id(APP_ID);
                // WinRT needs COM initialized on this worker thread.
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(
                        None,
                        windows::Win32::System::Com::COINIT_MULTITHREADED,
                    );
                }
                let id_for_click = chat_id.clone();
                let tx_click = tx.clone();
                let toast = Toast::new(APP_ID)
                    .title(title.as_str())
                    .text1(body.as_str())
                    .duration(Duration::Short)
                    .on_activated(move |_action| {
                        let _ = tx_click.try_send(AppEvent::NotificationClicked {
                            chat_id: id_for_click.clone(),
                            is_mote,
                        });
                        Ok(())
                    });
                let _ = toast.show();
            });
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = chat_key;
        }
    }

    /// Resolved chat ids linked to any mote.
    pub fn mote_chat_keys(&self) -> Vec<String> {
        self.motes
            .get("motes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("chat_id").and_then(Value::as_str))
                    .filter(|id| !id.trim().is_empty())
                    .map(|id| self.resolve_chat_key(id))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// True when a mote's chat finished in the background and is still unseen.
    pub fn mote_notice_pending(&self) -> bool {
        self.mote_chat_keys()
            .iter()
            .any(|key| self.finished_notices.contains(key))
    }

    /// True when any mote is working right now: a background job is running or
    /// a mote's own chat is streaming a reply.
    pub fn any_mote_working(&self) -> bool {
        let background = self
            .motes
            .get("motes")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .any(|m| m.get("working").and_then(Value::as_bool).unwrap_or(false))
            });
        let mut mote_chats = self.mote_chat_keys();
        mote_chats.extend(self.party_chat_keys());
        let streaming = self.streaming_keys.iter().any(|k| mote_chats.contains(k));
        background || streaming
    }

    /// True when this chat's reply finished while the user was elsewhere.
    pub fn chat_finished_notice(&self, chat_id: &str) -> bool {
        self.finished_notices.contains(chat_id)
            || self.finished_notices.contains(&self.resolve_chat_key(chat_id))
    }

    pub fn open_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_party_stream_on_exit(view, cx);
        if view == View::Settings && self.view != View::Settings {
            self.settings_from = (self.view, self.active_project.clone());
        }
        if view != View::Motes {
            self.stop_mote_voice(cx);
        }
        self.view = view;
        self.open_menu = None;
        crate::ui::views::week::week_reset();
        self.active_project = None;
        self.show_model_picker = false;
        self.preset_menu_open = false;
        self.crew_menu_open = false;
        if view != View::Chat {
            self.landing_exiting = false;
            self.landing_task = None;
        }
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        if view == View::Motes {
            self.mote_fresh_chat = false;
            // Opening Motes clears any "reply finished" notice for its chats.
            for key in self.mote_chat_keys() {
                self.finished_notices.remove(&key);
            }
        }
        if view == View::Notes {
            self.notes_loaded = false;
            self.spawn_load_view(View::Notes, cx);
        } else if view == View::Motes {
            self.motes_loaded = false;
            self.spawn_load_view(View::Motes, cx);
        } else if view != View::Chat {
            self.spawn_load_view(view, cx);
        }
        if view == View::Today {
            self.home_ask_input.update(cx, |i, cx| i.focus(window, cx));
        }
        if view == View::Chat {
            self.focus_composer(window, cx);
            self.room_follow(cx);
        }
        cx.notify();
    }

    pub(crate) fn stop_party_stream_on_exit(&mut self, next: View, cx: &mut Context<Self>) {
        if should_stop_party_stream(self.view, next, self.party_session.is_some(), self.active_chat_streaming()) {
            self.stop_stream(cx);
        }
    }

    pub fn open_chat(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_party_stream_on_exit(View::Chat, cx);
        let id = self.resolve_chat_key(id);
        // The sidebar always shows the chat you open: one from outside its project slides it back home.
        if let Some(project) = &self.sidebar_project {
            if self.chat_summaries.iter().any(|c| c.id == id && &c.project_id != project) {
                self.sidebar_project = None;
            }
        }
        // Opening a chat clears its "reply finished" dot.
        self.finished_notices.remove(&id);
        self.swap_draft(id.clone(), cx);
        let switching_chats = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)) != Some(id.clone());
        if switching_chats {
            self.artifact_webviews.close_all();
        }
        if self.artifact_open.as_ref().is_some_and(|o| o.chat_key != id) {
            self.artifact_open = None;
        }
        // Reopening a chat that belongs to a mote or a party keeps its voice active.
        self.mote_session = self
            .motes
            .get("motes")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|m| m.get("chat_id").and_then(Value::as_str) == Some(id.as_str()))
            })
            .and_then(|m| m.get("id").and_then(Value::as_str))
            .map(str::to_string);
        self.party_session = if self.mote_session.is_some() {
            None
        } else {
            self.motes
                .get("parties")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .find(|p| p.get("chat_id").and_then(Value::as_str) == Some(id.as_str()))
                })
                .and_then(|p| p.get("id").and_then(Value::as_str))
                .map(str::to_string)
        };
        if let Some(pid) = self.party_session.clone() {
            self.party_selected = Some(pid);
        }
        self.pending_mote_id = None;
        self.pending_party_id = None;
        self.mote_menu_open = false;
        self.mote_fresh_chat = false;
        self.active_chat_id = Some(id.clone());
        self.view = View::Chat;
        self.show_model_picker = false;
        self.preset_menu_open = false;
        self.crew_menu_open = false;
        self.chat_renaming = false;
        self.chat_export_open = false;
        self.chat_versions_open = false;
        self.chat_title_hover = false;
        self.landing_exiting = false;
        self.landing_task = None;
        self.hover_msg = None;
        self.fork_split = None;
        self.fork_merge = None;
        self.fork_pending = None;
        self.fork_split_done = false;
        self.fork_task = None;
        self.todo_collapsed = None;
        self.todo_collapsed_chat = None;
        self.slash_close_state();
        self.stream_follow = true;
        self.scroll.scroll_to_bottom();
        self.room_follow(cx);
        if !self.load_chat(&id) && self.chats.get(&id).is_some_and(|c| !c.crew_ids.is_empty()) {
            // Members may have answered while another chat was open.
            self.group_watch(id.clone(), cx);
        }
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Fetches a chat's messages. False when they are here already or on their way.
    pub(crate) fn load_chat(&mut self, id: &str) -> bool {
        if self.chats.get(id).is_some_and(|c| c.loaded || c.loading) {
            return false;
        }
        let title = self.chat_summaries.iter().find(|c| c.id == id).map(|c| c.title.clone()).unwrap_or_default();
        self.chats.insert(id.to_string(), UiChat::opening(id, title));
        let (api, tx, key) = (self.api.clone(), self.tx.clone(), id.to_string());
        runtime().spawn(async move {
            let evt = match api.get_chat(&key).await {
                Ok(chat) => AppEvent::ChatLoaded { key, chat },
                Err(e) => AppEvent::ChatLoadFailed { key, error: api_error_text(&e) },
            };
            let _ = tx.send(evt).await;
        });
        true
    }

    /// Chip x: hide the waiting message now, then tell the run to forget it and
    /// re-read the real list (if the run already took it, the list says so).
    pub fn cancel_queued(&mut self, chat_key: &str, entry_id: String, cx: &mut Context<Self>) {
        let Some(chat) = self.chats.get_mut(chat_key) else { return };
        crate::model::remove_queued(&mut chat.queued, &entry_id);
        let Some(sid) = chat.server_id.clone().or_else(|| (!chat_key.starts_with("tmp_")).then(|| chat_key.to_string())) else {
            cx.notify();
            return;
        };
        let (api, tx, key) = (self.api.clone(), self.tx.clone(), chat_key.to_string());
        runtime().spawn(async move {
            let _ = api.post(&format!("/api/chats/{sid}/queue/{entry_id}/cancel"), json!({})).await;
            if let Ok(q) = api.get(&format!("/api/chats/{sid}/queue")).await {
                let items = q.get("items").cloned().unwrap_or_else(|| json!([]));
                let _ = tx.send(AppEvent::MoteQueueSynced { chat_key: key, items }).await;
            }
        });
        cx.notify();
    }

    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |state, cx| state.focus(window, cx));
    }

    /// Re-render while typing so the form's hint line follows the field.
    fn on_redraw_event(this: &mut Root, _e: &Entity<InputState>, _ev: &InputEvent, _w: &mut Window, cx: &mut Context<Root>) {
        let _ = this;
        cx.notify();
    }

    fn on_project_name_event(
        this: &mut Root,
        _entity: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        match event {
            InputEvent::PressEnter { .. } => this.submit_new_project(cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        }
    }

    /// Opens the New project dialog with empty fields and focuses the name input.
    pub fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_modal_open = true;
        self.project_edit_id = None;
        self.project_creating = false;
        self.project_error = None;
        self.project_name_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.project_desc_input.update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    /// Opens the same dialog for an existing project: name, purpose, instructions, delete.
    pub fn open_edit_project(&mut self, proj: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let id = proj.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            return;
        }
        let name = proj.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let desc = proj.get("description").and_then(Value::as_str).unwrap_or("").to_string();
        self.project_modal_open = true;
        self.project_creating = false;
        self.project_error = None;
        self.project_edit_id = Some(id.clone());
        self.project_instr_orig = None;
        self.project_name_input.update(cx, |s, cx| {
            s.set_value(name, window, cx);
            s.focus(window, cx);
        });
        self.project_desc_input.update(cx, |s, cx| s.set_value(desc, window, cx));
        self.project_instr_input.update(cx, |s, cx| s.set_value("", window, cx));
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            if let Ok(v) = api.get(&format!("/api/projects/{id}/context")).await {
                let content = v.get("content").and_then(Value::as_str).unwrap_or("").to_string();
                let _ = tx.send(AppEvent::ProjectContextLoaded { id, content }).await;
            }
        });
        self.load_project_extras(self.project_edit_id.clone().unwrap_or_default(), cx);
        cx.notify();
    }

    /// Opens a project's page: its chats and files, and a message box that starts a chat in it.
    pub fn open_project(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // What is typed on this page starts a new chat, so no other chat may stay open behind it.
        self.new_chat(cx);
        self.load_project_extras(id.to_string(), cx);
        self.open_view(View::Projects, window, cx);
        self.active_project = Some(id.to_string());
        self.sidebar_project = Some(id.to_string());
        self.swap_draft(self.draft_key(), cx);
        self.focus_composer(window, cx);
    }

    /// Removes the project; its chats move to the main list and the folder is never touched.
    /// Asks before deleting a project, in React's words (`DeleteProjectDialog`), with a box
    /// to delete its chats too.
    pub fn ask_delete_project(&mut self, proj: &Value, cx: &mut Context<Self>) {
        let id = proj.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let name = proj.get("name").and_then(Value::as_str).unwrap_or_default();
        let folder = proj.get("folder").and_then(Value::as_str).unwrap_or_default();
        let chats = self.chat_summaries.iter().filter(|c| c.project_id == id).count();
        // Projects made before folders keep their files in zWork's own data.
        let own_files = folder.replace('\\', "/").ends_with(&format!("/projects/{id}/files"));
        let files = if own_files {
            "Its files move to your zWork folder and stay on your computer.".to_string()
        } else if !folder.is_empty() {
            format!("The folder {} and everything in it stay on your computer.", crate::ui::page::friendly_path(folder))
        } else {
            "Files on your computer aren't touched.".to_string()
        };
        let moved = if chats > 0 { "Its chats move to your chat list. " } else { "" };
        let question = crate::ui::page::Confirm {
            title: format!("Delete {}?", crate::ui::page::quoted(name)).into(),
            body: format!("Its instructions are removed. {moved}{files}").into(),
            keep: "Cancel".into(),
            confirm: "Delete project".into(),
            action: crate::ui::page::act(move |this, _, cx| {
                let with_chats = chats > 0 && crate::ui::page::confirm_also_ticked();
                this.delete_project(id.clone(), with_chats, cx)
            }),
        };
        if chats > 0 {
            self.ask_with_also(question, if chats == 1 { "Also delete its chat".to_string() } else { format!("Also delete its {chats} chats") }, cx);
        } else {
            self.ask(question, cx);
        }
    }

    pub fn delete_project(&mut self, id: String, delete_chats: bool, cx: &mut Context<Self>) {
        self.project_creating = true;
        if self.sidebar_project.as_deref() == Some(id.as_str()) {
            self.sidebar_project = None;
        }
        // Leave the deleted project's page now, so nothing reloads it afterwards.
        if self.active_project.as_deref() == Some(id.as_str()) {
            self.active_project = None;
        }
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let query = if delete_chats { "?delete_chats=true" } else { "" };
            let r = match api.delete(&format!("/api/projects/{id}{query}")).await {
                Ok(v) => match v.get("error").and_then(Value::as_str) {
                    Some(e) => Err(e.to_string()),
                    None if delete_chats => Ok("Project and its chats removed.".to_string()),
                    None => Ok("Project removed. Its chats are in your main list.".to_string()),
                },
                Err(e) => Err(api_error_text(&e)),
            };
            let _ = tx.send(AppEvent::ProjectSaved(r)).await;
        });
        cx.notify();
    }

    pub fn close_new_project(&mut self, cx: &mut Context<Self>) {
        if self.project_creating {
            return;
        }
        self.project_modal_open = false;
        self.project_error = None;
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Motes (always-on helpers — our take on ChatGPT's dots)
    // -----------------------------------------------------------------------

    /// The mote currently shown on the Motes page (first one when none is selected).
    pub(crate) fn current_mote(&self) -> Option<Value> {
        let motes = self.motes.get("motes").and_then(Value::as_array)?;
        let selected = self.mote_selected.as_deref();
        motes
            .iter()
            .find(|m| selected.is_some_and(|id| m.get("id").and_then(Value::as_str) == Some(id)))
            .or_else(|| motes.first())
            .cloned()
    }

    /// The party currently shown on the Motes page, if one is selected.
    pub(crate) fn current_party(&self) -> Option<Value> {
        let id = self.party_selected.as_deref()?;
        self.motes
            .get("parties")
            .and_then(Value::as_array)?
            .iter()
            .find(|p| p.get("id").and_then(Value::as_str) == Some(id))
            .cloned()
    }

    /// Resolved chat ids linked to any mote party.
    pub fn party_chat_keys(&self) -> Vec<String> {
        self.motes
            .get("parties")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| p.get("chat_id").and_then(Value::as_str))
                    .filter(|id| !id.trim().is_empty())
                    .map(|id| self.resolve_chat_key(id))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Switches the Motes page to a single mote.
    pub fn mote_choose_mote(&mut self, id: String, cx: &mut Context<Self>) {
        self.stop_mote_voice(cx);
        self.party_selected = None;
        self.party_session = None;
        self.pending_party_id = None;
        self.mote_selected = Some(id);
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        self.party_editor_open = false;
        self.mote_fresh_chat = false;
        self.mote_form_pending = None;
        self.active_chat_id = None;
        self.sync_mote_chat(cx);
        cx.notify();
    }

    /// Switches the Motes page to a party (group chat of motes).
    pub fn mote_choose_party(&mut self, id: String, cx: &mut Context<Self>) {
        self.stop_mote_voice(cx);
        self.party_selected = Some(id);
        self.mote_session = None;
        self.pending_mote_id = None;
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        self.party_editor_open = false;
        self.mote_fresh_chat = false;
        self.party_session = None;
        self.active_chat_id = None;
        self.sync_mote_chat(cx);
        cx.notify();
    }

    /// Creates another mote (cycling to an unused look) and opens its edit
    /// sheet so the user can name it and give it a focus.
    pub fn mote_create_new(&mut self, cx: &mut Context<Self>) {
        let looks = ["aurora", "ember", "moss", "tide", "dusk", "rose", "gold"];
        let list = self
            .motes
            .get("motes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let used: Vec<String> = list
            .iter()
            .filter_map(|m| m.get("look").and_then(Value::as_str).map(str::to_string))
            .collect();
        let look = looks
            .iter()
            .find(|l| !used.iter().any(|u| u == *l))
            .copied()
            .unwrap_or(looks[list.len() % looks.len()]);
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        self.party_editor_open = false;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api
                .post("/api/motes/save", json!({ "name": "", "look": look }))
                .await
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::MoteCreated(r)).await;
        });
        cx.notify();
    }

    /// Opens the party editor for a brand-new party.
    pub fn mote_party_new(&mut self, cx: &mut Context<Self>) {
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        self.party_editor_open = true;
        self.party_editing_id = None;
        self.party_error = None;
        self.party_saving = false;
        self.party_members_selected = Vec::new();
        self.party_form_pending = Some((String::new(), Vec::new()));
        cx.notify();
    }

    /// Opens the party editor for the party currently shown.
    pub fn mote_party_edit(&mut self, cx: &mut Context<Self>) {
        let Some(party) = self.current_party() else { return };
        let id = s(&party, "id");
        let name = s(&party, "name");
        let ids: Vec<String> = party
            .get("mote_ids")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        self.party_editor_open = true;
        self.party_editing_id = Some(id);
        self.party_error = None;
        self.party_saving = false;
        self.party_members_selected = ids.clone();
        self.party_form_pending = Some((name, ids));
        cx.notify();
    }

    pub fn mote_party_toggle_member(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(pos) = self.party_members_selected.iter().position(|x| *x == id) {
            self.party_members_selected.remove(pos);
        } else if self.party_members_selected.len() < 5 {
            self.party_members_selected.push(id);
            if self.party_error.as_deref() == Some("Pick at least 2 motes for a party.") {
                if self.party_members_selected.len() >= 2 {
                    self.party_error = None;
                }
            }
        } else {
            self.party_error = Some("A party can have up to 5 motes.".into());
        }
        cx.notify();
    }

    pub fn mote_party_save(&mut self, cx: &mut Context<Self>) {
        if self.party_saving {
            return;
        }
        if self.party_members_selected.len() < 2 {
            self.party_error = Some("Pick at least 2 motes for a party.".into());
            cx.notify();
            return;
        }
        let name = self.party_name_input.read(cx).value().trim().to_string();
        let mut body = json!({ "name": name, "mote_ids": self.party_members_selected.clone() });
        if let Some(id) = &self.party_editing_id {
            body["id"] = json!(id);
        }
        self.party_saving = true;
        self.party_error = None;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api
                .post("/api/motes/parties/save", body)
                .await
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::PartySaved(r)).await;
        });
        cx.notify();
    }

    pub fn mote_party_delete(&mut self, id: String, cx: &mut Context<Self>) {
        if id.trim().is_empty() {
            return;
        }
        self.party_editor_open = false;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api
                .post("/api/motes/parties/delete", json!({ "id": id }))
                .await
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::PartyDeleted(r)).await;
        });
        cx.notify();
    }

    fn on_mote_message_event(
        this: &mut Root,
        _entity: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        match event {
            InputEvent::PressEnter { shift, .. } => {
                if !*shift {
                    this.mote_send_message(window, cx);
                }
            }
            InputEvent::Change => {
                // Typing narrows/changes the @mention query; re-open the popup
                // and restart keyboard selection at the best match.
                this.mote_mention_dismissed = false;
                this.mote_mention_index = 0;
                cx.notify();
            }
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
        }
    }

    /// Active `@mention` token in the Motes composer (party chats only): byte
    /// index of the `@` and party members that match what's typed after it,
    /// closest first. `None` when the text isn't in a mention.
    pub(crate) fn mote_mention_state(&self, cx: &App) -> Option<(usize, Vec<Value>)> {
        if self.mote_mention_dismissed {
            return None;
        }
        let party = self.current_party()?;
        let text = self.mote_message_input.read(cx).value().to_string();
        let at = text.rfind('@')?;
        if at > 0 {
            let prev = text[..at].chars().next_back()?;
            if prev.is_alphanumeric() || prev == '@' {
                return None;
            }
        }
        let query = &text[at + 1..];
        if query.contains('\n') || query.chars().count() > 24 {
            return None;
        }
        let q = query.trim().to_lowercase();
        let members = party
            .get("members")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut scored: Vec<(i32, usize, Value)> = Vec::new();
        for (i, m) in members.into_iter().enumerate() {
            let name = m.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let nl = name.to_lowercase();
            if nl.is_empty() {
                continue;
            }
            let score = if q.is_empty() {
                Some(0)
            } else if let Some(pos) = nl.find(&q) {
                if pos == 0 {
                    Some(0)
                } else if nl
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| !w.is_empty() && w.starts_with(&q))
                {
                    Some(1)
                } else {
                    Some(2)
                }
            } else {
                // Subsequence fuzzy match, e.g. "mt2" matches "Mote 2".
                let mut want = q.chars().filter(|c| !c.is_whitespace()).peekable();
                let mut matched = 0usize;
                let mut gap = 0usize;
                for c in nl.chars() {
                    if want.peek() == Some(&c) {
                        want.next();
                        matched += 1;
                    } else if matched > 0 && want.peek().is_some() && c != ' ' {
                        gap += 1;
                    }
                }
                (want.peek().is_none() && matched > 0).then(|| 3 + gap.min(24) as i32)
            };
            if let Some(s) = score {
                scored.push((s, i, m));
            }
        }
        scored.sort_by_key(|(s, i, _)| (*s, *i));
        let matches: Vec<Value> = scored.into_iter().map(|(_, _, m)| m).collect();
        if matches.is_empty() {
            None
        } else {
            Some((at, matches))
        }
    }

    /// Replaces the active @mention token in the Motes composer with `@Name `.
    pub fn mote_mention_choose(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, _)) = self.mote_mention_state(cx) else { return };
        let text = self.mote_message_input.read(cx).value().to_string();
        let mut next = text[..at].to_string();
        next.push('@');
        next.push_str(name);
        next.push(' ');
        self.mote_mention_index = 0;
        self.mote_mention_dismissed = false;
        self.mote_message_input.update(cx, |state, cx| {
            state.set_value(next, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// Accepts the highlighted @mention suggestion (Tab / Enter).
    pub fn mote_mention_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, matches)) = self.mote_mention_state(cx) else { return };
        if matches.is_empty() {
            return;
        }
        let idx = self.mote_mention_index.min(matches.len() - 1);
        let name = matches[idx]
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !name.is_empty() {
            self.mote_mention_choose(&name, window, cx);
        }
    }

    /// Keyboard handling for the @mention popup (captured before the input):
    /// ↑/↓ move the highlight, Tab/Enter pick it, Esc closes it.
    pub fn mote_mention_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_, matches)) = self.mote_mention_state(cx) else { return false };
        if matches.is_empty() {
            return false;
        }
        let key = ev.keystroke.key.to_string();
        match key.as_str() {
            "down" => {
                self.mote_mention_index = (self.mote_mention_index + 1).min(matches.len() - 1);
                cx.notify();
                true
            }
            "up" => {
                self.mote_mention_index = self.mote_mention_index.saturating_sub(1);
                cx.notify();
                true
            }
            "tab" | "enter" => {
                self.mote_mention_accept(window, cx);
                true
            }
            "escape" => {
                self.mote_mention_dismissed = true;
                cx.notify();
                true
            }
            _ => false,
        }
    }

    /// Saves the name + standing focus of the selected mote.
    pub fn mote_save(&mut self, cx: &mut Context<Self>) {
        if self.mote_saving {
            return;
        }
        let Some(mote) = self.current_mote() else { return };
        let id = s(&mote, "id");
        let name = self.mote_name_input.read(cx).value().trim().to_string();
        let focus = self.mote_focus_input.read(cx).value().trim().to_string();
        self.mote_saving = true;
        self.mote_error = None;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api
                .save_mote(json!({ "id": id, "name": name, "instructions": focus }))
                .await
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::MotesLoaded(r)).await;
        });
        cx.notify();
    }

    /// Saves a new look (orb palette) for the selected mote immediately.
    pub fn mote_set_look(&mut self, look: &str, cx: &mut Context<Self>) {
        let Some(mote) = self.current_mote() else { return };
        let id = s(&mote, "id");
        let look = look.to_string();
        self.mote_menu_open = false;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            if let Ok(v) = api.save_mote(json!({ "id": id, "look": look })).await {
                let _ = tx.send(AppEvent::MotesLoaded(Ok(v))).await;
            }
        });
        cx.notify();
    }

    /// Pauses or resumes the selected mote.
    pub fn mote_toggle_pause(&mut self, cx: &mut Context<Self>) {
        let Some(mote) = self.current_mote() else { return };
        let id = s(&mote, "id");
        let paused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
        self.mote_menu_open = false;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api
                .pause_mote(json!({ "id": id, "paused": !paused }))
                .await
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::MotesLoaded(r)).await;
        });
        cx.notify();
    }

    /// Deletes the selected mote (the backend keeps at least one fresh mote).
    pub fn mote_delete(&mut self, cx: &mut Context<Self>) {
        let Some(mote) = self.current_mote() else { return };
        let id = s(&mote, "id");
        self.mote_menu_open = false;
        self.motes_loaded = false;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api
                .delete_mote(json!({ "id": id }))
                .await
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::MotesLoaded(r)).await;
        });
        self.toast("Mote removed");
        cx.notify();
    }

    /// Makes sure the Motes page is looking at the selected mote's conversation
    /// (loading it from the sidecar when needed).
    pub(crate) fn sync_mote_chat(&mut self, _cx: &mut Context<Self>) {
        // A party has its own linked conversation.
        if let Some(party) = self.current_party() {
            let pid = s(&party, "id");
            self.party_session = Some(pid);
            self.mote_session = None;
            if self.mote_fresh_chat {
                return;
            }
            let chat_id = s(&party, "chat_id");
            if chat_id.is_empty() {
                if !self.active_chat_streaming() {
                    self.active_chat_id = None;
                }
                return;
            }
            if self.active_chat_id.as_deref() != Some(chat_id.as_str()) {
                self.active_chat_id = Some(chat_id.clone());
            }
            if !self.load_chat(&chat_id) {
                self.mote_thread_scroll.scroll_to_bottom();
            }
            return;
        }
        self.party_session = None;
        let Some(mote) = self.current_mote() else { return };
        let mote_id = s(&mote, "id");
        self.mote_session = Some(mote_id);
        if self.mote_fresh_chat {
            return;
        }
        let chat_id = s(&mote, "chat_id");
        if chat_id.is_empty() {
            // A brand-new conversation that is still streaming hasn't been
            // linked on the server yet: keep showing it.
            if !self.active_chat_streaming() {
                self.active_chat_id = None;
            }
            return;
        }
        if self.active_chat_id.as_deref() != Some(chat_id.as_str()) {
            self.active_chat_id = Some(chat_id.clone());
        }
        if !self.load_chat(&chat_id) {
            self.mote_thread_scroll.scroll_to_bottom();
        }
    }

    /// Sends the quick-reply text typed on the Motes page.
    pub fn mote_send_quick(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.mote_message_input.update(cx, |state, cx| state.set_value(text, window, cx));
        self.mote_send_message(window, cx);
    }

    /// Sends the message typed on the Motes page: chats with the selected mote
    /// right inside the iMessage-style Motes view, in its own voice.
    pub fn mote_send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.mote_message_input.read(cx).value().trim().to_string();
        if message.is_empty() {
            return;
        }
        if self.voice_into_mote && (self.voice_listening || self.voice_writing) {
            self.cancel_dictation(cx);
        }
        // Party mode: the Motes page is showing a group chat of several motes.
        let party_mode = self.current_party();
        let (id, chat_id) = if let Some(party) = &party_mode {
            let members = party.get("members").and_then(Value::as_array).cloned().unwrap_or_default();
            let any_active = members
                .iter()
                .any(|m| !m.get("paused").and_then(Value::as_bool).unwrap_or(false));
            if !any_active {
                self.toast("Everyone in this party is paused. Resume a mote to chat.");
                cx.notify();
                return;
            }
            (s(party, "id"), s(party, "chat_id"))
        } else {
            let Some(mote) = self.current_mote() else { return };
            if mote.get("paused").and_then(Value::as_bool).unwrap_or(false) {
                let name = mote.get("name").and_then(Value::as_str).unwrap_or("Your mote").to_string();
                self.toast(format!("{name} is paused — resume it to chat."));
                cx.notify();
                return;
            }
            (s(&mote, "id"), s(&mote, "chat_id"))
        };

        // The conversation is still replying: hand the new message to its live
        // run (server-side steer) instead of blocking. It joins the reply at the
        // agent's next step, and the open stream rotates the thread to show it
        // as the next user bubble. Any other convo can start its own stream.
        let active_key = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k));
        // After "New chat" the stored chat_id still points at the old (possibly
        // streaming) conversation; a fresh chat never steers into it.
        let linked_key = (!self.mote_fresh_chat && !chat_id.is_empty()).then(|| self.resolve_chat_key(&chat_id));
        let stream_key = active_key
            .filter(|k| self.streaming_keys.contains(k))
            .or_else(|| linked_key.filter(|k| self.streaming_keys.contains(k)));
        if let Some(stream_key) = stream_key {
            let server_id = self
                .chats
                .get(&stream_key)
                .and_then(|c| c.server_id.clone())
                .or_else(|| (!stream_key.starts_with("tmp_")).then(|| stream_key.clone()));
            let Some(sid) = server_id else {
                self.toast("One second, still starting up.");
                cx.notify();
                return;
            };
            self.mote_message_input.update(cx, |state, cx| state.set_value("", window, cx));
            self.mote_menu_open = false;
            self.mote_thread_scroll.scroll_to_bottom();
            let api = self.api.clone();
            let tx = self.tx.clone();
            let key_for_queue = stream_key.clone();
            runtime().spawn(async move {
                match api
                    .post(&format!("/api/chats/{sid}/steer"), json!({ "message": message }))
                    .await
                {
                    Ok(v) if v.get("queued").and_then(Value::as_bool) == Some(true) => {
                        // Refresh the waiting-message chips right away.
                        if let Ok(q) = api.get(&format!("/api/chats/{sid}/queue")).await {
                            let items = q.get("items").cloned().unwrap_or_else(|| json!([]));
                            let _ = tx
                                .send(AppEvent::MoteQueueSynced { chat_key: key_for_queue, items })
                                .await;
                        }
                    }
                    Ok(_) => {
                        // The reply ended in the meantime; give the text back.
                        let _ = tx.send(AppEvent::MoteResendText(message)).await;
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                        let _ = tx.send(AppEvent::MoteResendText(message)).await;
                    }
                }
            });
            cx.notify();
            return;
        }

        let starting_fresh = self.mote_fresh_chat || chat_id.is_empty();
        self.mote_message_input.update(cx, |state, cx| state.set_value("", window, cx));
        self.mote_menu_open = false;
        self.mote_fresh_chat = false;
        if party_mode.is_some() {
            self.pending_party_id = Some(id.clone());
            self.party_session = Some(id);
            self.pending_mote_id = None;
            self.mote_session = None;
        } else {
            self.pending_mote_id = Some(id.clone());
            self.mote_session = Some(id);
            self.pending_party_id = None;
            self.party_session = None;
        }
        if starting_fresh {
            self.active_chat_id = None;
        } else {
            // Continue the existing conversation. If it is still loading from
            // the sidecar, use the fresh-chat path instead so nothing is lost.
            let ready = self
                .chats
                .get(&chat_id)
                .is_some_and(|c| c.loaded && !c.loading && !c.streaming);
            self.active_chat_id = if ready { Some(chat_id) } else { None };
        }
        self.composer.update(cx, |state, cx| state.set_value(message, window, cx));
        self.send_message(window, cx);
        self.mote_thread_scroll.scroll_to_bottom();
    }

    /// Starts a fresh conversation on the Motes page (the next message opens a
    /// new linked chat for the selected mote; the old chat stays in history).
    pub fn mote_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_mote_voice(cx);
        self.mote_menu_open = false;
        self.mote_profile_open = false;
        // An in-flight reply keeps streaming in the background; the fresh chat
        // starts its own independent conversation.
        self.mote_message_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.active_chat_id = None;
        self.mote_fresh_chat = true;
        self.mote_thread_scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Runs, pauses/resumes or deletes one of the selected mote's standing
    /// jobs from the Motes page, then refreshes the mote (jobs + activity).
    pub fn mote_job_action(
        &mut self,
        task_id: String,
        action: &'static str,
        enabled_now: bool,
        cx: &mut Context<Self>,
    ) {
        if task_id.trim().is_empty() {
            return;
        }
        let api = self.api.clone();
        let tx = self.tx.clone();
        let path = format!("/api/schedules/{}", task_id);
        runtime().spawn(async move {
            let res = match action {
                "toggle" => api.patch(&path, json!({ "enabled": !enabled_now })).await,
                "run" => api.post(&format!("{path}/run"), json!({})).await,
                "delete" => api.delete(&path).await,
                _ => Ok(Value::Null),
            };
            match res {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(Value::as_str) {
                        let _ = tx.send(AppEvent::Toast(err.to_string())).await;
                    } else if action == "run" {
                        let _ = tx
                            .send(AppEvent::Toast(
                                "Running now — the result shows up here and in your Inbox.".into(),
                            ))
                            .await;
                    } else if action == "delete" {
                        let _ = tx.send(AppEvent::Toast("Job removed".into())).await;
                    }
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                }
            }
            let r = api.list_motes().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::MotesLoaded(r)).await;
        });
        cx.notify();
    }

    /// Creates a project via `POST /api/projects` (new folder in Documents/zWork).
    pub fn submit_new_project(&mut self, cx: &mut Context<Self>) {
        if self.project_creating {
            return;
        }
        let name = self.project_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.project_error = Some("Give the project a name.".into());
            cx.notify();
            return;
        }
        let description = self.project_desc_input.read(cx).value().trim().to_string();
        self.project_creating = true;
        self.project_error = None;
        let api = self.api.clone();
        let tx = self.tx.clone();
        if let Some(id) = self.project_edit_id.clone() {
            let instr = self.project_instr_input.read(cx).value().to_string();
            // Only write instructions we loaded and the user changed.
            let instr_change = self.project_instr_orig.as_deref().filter(|o| *o != instr).map(|_| instr);
            runtime().spawn(async move {
                let r = async {
                    let v = api
                        .patch(&format!("/api/projects/{id}"), json!({ "name": name, "description": description }))
                        .await
                        .map_err(|e| api_error_text(&e))?;
                    if let Some(e) = v.get("error").and_then(Value::as_str) {
                        return Err(e.to_string());
                    }
                    if let Some(content) = instr_change {
                        api.put(&format!("/api/projects/{id}/context"), json!({ "content": content }))
                            .await
                            .map_err(|e| api_error_text(&e))?;
                    }
                    Ok(String::new())
                }
                .await;
                let _ = tx.send(AppEvent::ProjectSaved(r)).await;
            });
            cx.notify();
            return;
        }
        runtime().spawn(async move {
            let r = api.create_project(&name, &description).await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::ProjectCreated(r)).await;
        });
        cx.notify();
    }

    fn on_composer_event(
        this: &mut Root,
        _entity: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        match event {
            InputEvent::PressEnter { shift, .. } => {
                if !*shift {
                    if this.slash_open {
                        // Fallback if the capture-phase handler didn't consume Enter.
                        this.slash_accept(window, cx);
                    } else {
                        this.send_message(window, cx);
                        // The box puts the line break in before telling us; with nothing to
                        // send it would stay as a blank line. (Not `submit_on_enter`: it hands
                        // Enter on, and a platform may then type it anyway.)
                        if this.composer_text(cx).trim().is_empty() {
                            this.composer.update(cx, |state, cx| state.set_value("", window, cx));
                        }
                    }
                }
            }
            InputEvent::Change | InputEvent::Focus => this.refresh_slash_menu(cx),
            InputEvent::Blur => {
                if this.slash_open {
                    this.slash_close_state();
                }
                cx.notify();
            }
        }
    }

    fn on_chat_title_event(
        this: &mut Root,
        _entity: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        match event {
            InputEvent::PressEnter { shift, .. } => {
                if !*shift {
                    this.chat_commit_rename(window, cx);
                }
            }
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        }
    }

    fn on_chat_question_event(
        this: &mut Root,
        _entity: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        match event {
            InputEvent::PressEnter { shift, .. } => {
                if !*shift {
                    this.chat_submit_question_input(window, cx);
                }
            }
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        }
    }

    fn on_chat_gate_event(
        this: &mut Root,
        _entity: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        match event {
            InputEvent::PressEnter { shift, .. } => {
                if !*shift {
                    this.chat_submit_gate_instruction(window, cx);
                }
            }
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        }
    }

    /// Opens the inline title editor seeded with the active chat's title.
    pub fn chat_begin_rename(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_export_open = false;
        self.chat_versions_open = false;
        self.chat_renaming = true;
        let title = title.to_string();
        self.chat_title_input.update(cx, |state, cx| {
            state.set_value(title, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// Commits the inline title edit (Enter / check button). Empty or unchanged titles are ignored.
    pub fn chat_commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chat_renaming {
            return;
        }
        self.chat_renaming = false;
        let title = self.chat_title_input.read(cx).value().trim().to_string();
        if let Some(id) = self.active_chat_id.clone() {
            let key = self.resolve_chat_key(&id);
            let current = self.chats.get(&key).map(|c| c.display_title()).unwrap_or_default();
            if !title.is_empty() && title != current {
                let server_id = self
                    .chats
                    .get(&key)
                    .and_then(|c| c.server_id.clone())
                    .or_else(|| (!key.starts_with("tmp_")).then(|| key.clone()));
                if let Some(sid) = server_id {
                    self.rename_chat(&sid, &title, cx);
                } else {
                    // Local placeholder chat (not named by the server yet): update locally.
                    if let Some(chat) = self.chats.get_mut(&key) {
                        chat.title = title.clone();
                    }
                    if let Some(s) = self.chat_summaries.iter_mut().find(|c| c.id == key) {
                        s.title = title.clone();
                    }
                }
            }
        }
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Cancels the inline title edit (Escape / X button).
    pub fn chat_cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_renaming = false;
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Answers the pending question card from its inline free-text row.
    pub fn chat_submit_question_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.chat_question_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.chat_question_input.update(cx, |state, cx| state.set_value("", window, cx));
        self.answer_question(&text, cx);
        self.focus_composer(window, cx);
    }

    /// Resolves the pending permission card without an alternative instruction.
    pub fn chat_resolve_gate(&mut self, approve: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_gate_input.update(cx, |state, cx| state.set_value("", window, cx));
        self.resolve_gate(approve, cx);
        self.focus_composer(window, cx);
    }

    /// Denies with an instruction: resolves the gate as denied and sends the text as the next message.
    pub fn chat_submit_gate_instruction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.chat_gate_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.chat_gate_input.update(cx, |state, cx| state.set_value("", window, cx));
        self.resolve_gate(false, cx);
        // Send as the next message: if the run is still winding down this
        // steers into it, otherwise it starts the next turn.
        self.set_composer_text(&text, window, cx);
        self.send_message(window, cx);
    }

    pub fn composer_text(&self, cx: &App) -> String {
        self.composer.read(cx).value().to_string()
    }

    /// The open chat's local key and server id (none for a chat still starting).
    fn active_chat_server_id(&self) -> Option<(String, String)> {
        let key = self.resolve_chat_key(self.active_chat_id.as_deref()?);
        let sid = self
            .chats
            .get(&key)
            .and_then(|c| c.server_id.clone())
            .or_else(|| (!key.starts_with("tmp_")).then(|| key.clone()))?;
        Some((key, sid))
    }

    /// Load the Versions menu: replies kept from before a message was edited.
    pub fn chat_branches_load(&mut self, cx: &mut Context<Self>) {
        let Some((key, sid)) = self.active_chat_server_id() else {
            self.chat_branches = Some((String::new(), Ok(Vec::new())));
            return;
        };
        self.chat_branches = None;
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let result = api
                .get(&format!("/api/chats/{sid}/branches"))
                .await
                .map(|v| v.get("branches").and_then(Value::as_array).cloned().unwrap_or_default())
                .map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::ChatBranches { key, result }).await;
        });
        cx.notify();
    }

    /// Bring an earlier version back (`restore`) or delete it, then reload.
    pub fn chat_branch_action(&mut self, branch_id: String, restore: bool, cx: &mut Context<Self>) {
        let Some((key, sid)) = self.active_chat_server_id() else { return };
        if restore {
            self.chat_versions_open = false;
        }
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let path = format!("/api/chats/{sid}/branches/{branch_id}");
            let r = if restore { api.post(&path, json!({})).await } else { api.delete(&path).await };
            let ok = matches!(&r, Ok(v) if v.get("success").and_then(Value::as_bool) != Some(false));
            if !ok {
                let msg = match r {
                    Err(e) => api_error_text(&e),
                    Ok(_) => "That version couldn't be found. It may have been removed already.".into(),
                };
                let _ = tx.send(AppEvent::Toast(msg)).await;
            }
            if let Ok(chat) = api.get_chat(&sid).await {
                let _ = tx.send(AppEvent::ChatLoaded { key: key.clone(), chat }).await;
            }
            if !restore {
                let result = api
                    .get(&format!("/api/chats/{sid}/branches"))
                    .await
                    .map(|v| v.get("branches").and_then(Value::as_array).cloned().unwrap_or_default())
                    .map_err(|e| api_error_text(&e));
                let _ = tx.send(AppEvent::ChatBranches { key, result }).await;
            } else if ok {
                let _ = tx.send(AppEvent::Toast("Brought back the earlier version.".into())).await;
            }
        });
        cx.notify();
    }

    /// "After this": queue the composer text to send once the running reply ends.
    pub fn queue_follow_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_message_as(true, window, cx);
    }

    /// Starts a new chat with `text`. A new chat typed but not sent yet waits under "New chat".
    /// False when it could not be sent at all; `text` is the caller's to keep then.
    pub(crate) fn ask_now(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.new_chat(cx);
        self.open_view(View::Chat, window, cx);
        let waiting = (self.typed(cx), std::mem::take(&mut self.attachments));
        self.composer.update(cx, |state, cx| state.set_value(text, window, cx));
        self.send_message(window, cx);
        // Sending empties the box; a refusal leaves the text in it.
        let sent = self.composer_text(cx).is_empty();
        if !sent {
            self.composer.update(cx, |state, cx| state.set_value(waiting.0.clone(), window, cx));
            self.attachments = waiting.1;
            return false;
        }
        self.draft_for = self.draft_key();
        self.drafts.insert(String::new(), waiting);
        true
    }

    /// Home's day; quietly, because the page itself says when it fails.
    pub(crate) fn today_fetch(&self) {
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let r = api.list_today().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::TodayLoaded(r)).await;
        });
    }

    pub fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_message_as(false, window, cx);
    }

    fn send_message_as(&mut self, follow_up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer_text(cx).trim().to_string();
        if text.is_empty() && self.attachments.is_empty() {
            return;
        }
        if self.attachments.iter().any(|a| a.path.is_none()) {
            self.toast("Still uploading your file. Try again in a second.");
            cx.notify();
            return;
        }
        // Sending while dictating ends listening/transcription first.
        if self.composer_voice() != (false, false) {
            self.cancel_dictation(cx);
        }
        // A pending question morphs the composer into its free-text answer row.
        let pending_question = self
            .active_chat_id
            .as_deref()
            .map(|id| self.resolve_chat_key(id))
            .and_then(|key| self.chats.get(&key))
            .is_some_and(|c| c.pending_question.is_some());
        if pending_question {
            self.composer.update(cx, |state, cx| state.set_value("", window, cx));
            self.answer_question(&text, cx);
            return;
        }
        // A crew group chat answers through its own route, member by member.
        let group_key = self
            .active_chat_id
            .as_deref()
            .map(|k| self.resolve_chat_key(k))
            .filter(|k| self.chats.get(k).is_some_and(crate::ui::views::crew_extras::is_group));
        if let Some(gk) = group_key {
            self.group_send(&gk, text, window, cx);
            return;
        }
        // Not on screen yet, or still being stopped: keep the text in the box.
        // Sending now would quietly start another chat.
        let active = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k));
        if let Some(key) = &active {
            let why = if self.stop_wanted.contains(key) {
                Some("One second, still stopping the last reply.")
            } else if self.chats.get(key).is_some_and(|c| !c.loaded) {
                Some("This chat isn't open yet, so your message wasn't sent.")
            } else {
                None
            };
            if let Some(why) = why {
                self.toast(why);
                return cx.notify();
            }
        }
        // Sending in a chat that is still streaming: steer into its live run
        // (the stream rotates the thread) instead of starting a second run on
        // the same chat. Other chats are free to start their own streams in
        // parallel; nothing here pauses work elsewhere.
        let stream_key = self
            .active_chat_id
            .as_deref()
            .map(|k| self.resolve_chat_key(k))
            .filter(|k| self.streaming_keys.contains(k));
        if let Some(sk) = stream_key {
            if !self.attachments.is_empty() {
                self.toast("Files can go with your next message, once this reply is done.");
                cx.notify();
                return;
            }
            let server_id = self
                .chats
                .get(&sk)
                .and_then(|c| c.server_id.clone())
                .or_else(|| (!sk.starts_with("tmp_")).then(|| sk.clone()));
            let Some(sid) = server_id else {
                self.toast("One second, still starting up.");
                cx.notify();
                return;
            };
            self.composer.update(cx, |state, cx| state.set_value("", window, cx));
            self.slash_close_state();
            self.stream_follow = true;
            self.scroll.scroll_to_bottom();
            let api = self.api.clone();
            let tx = self.tx.clone();
            let key_for_queue = sk.clone();
            // "After this" waits for the reply to end; a steer joins it now.
            let path = if follow_up { format!("/api/chats/{sid}/follow-up") } else { format!("/api/chats/{sid}/steer") };
            runtime().spawn(async move {
                match api.post(&path, json!({ "message": text })).await
                {
                    Ok(v) if v.get("queued").and_then(Value::as_bool) == Some(true) => {
                        if let Ok(q) = api.get(&format!("/api/chats/{sid}/queue")).await {
                            let items = q.get("items").cloned().unwrap_or_else(|| json!([]));
                            let _ = tx
                                .send(AppEvent::MoteQueueSynced { chat_key: key_for_queue, items })
                                .await;
                        }
                    }
                    Ok(_) => {
                        let _ = tx.send(AppEvent::Toast("The reply just finished. Press send to deliver that message.".into())).await;
                        let _ = tx.send(AppEvent::ComposerRestore { key: sk, text }).await;
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                        let _ = tx.send(AppEvent::ComposerRestore { key: sk, text }).await;
                    }
                }
            });
            cx.notify();
            return;
        }
        if self.screen != Screen::Main {
            return;
        }
        let atts = std::mem::take(&mut self.attachments);
        let ui_atts: Vec<UiAttachment> = atts.iter().map(crate::attach::Attachment::shown).collect();
        let title_src = if text.is_empty() {
            atts.first().map(|a| a.name.clone()).unwrap_or_default()
        } else {
            text.clone()
        };
        // Sent from a project's page: the new chat belongs to that project.
        let in_project = self.active_project.clone().filter(|_| self.view == View::Projects);
        // First message from the landing: let it collapse before revealing the chat.
        let from_landing = self.view == View::Chat && self.shows_landing();
        // Clear the composer.
        self.composer.update(cx, |state, cx| state.set_value("", window, cx));
        self.slash_close_state();

        // Determine / create the target chat.
        let existing = active.filter(|key| self.chats.contains_key(key) && !key.starts_with("tmp_"));
        let chat_key = if let Some(key) = existing {
            key
        } else {
            // Reuse an empty loaded active chat even if it was created on the server.
            if let Some(id) = self.active_chat_id.clone() {
                if let Some(c) = self.chats.get_mut(&id) {
                    if !c.streaming && c.error.is_none() && c.id.starts_with("tmp_") {
                        id
                    } else {
                        let new_key = format!("tmp_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
                        let title = title_from_message(&title_src);
                        let mut c = UiChat::new_temp(new_key.clone(), title, self.model.clone());
                        c.push_user_message_with_attachments(&text, &ui_atts);
                        c.push_assistant_placeholder();
                        c.messages.first_mut().map(|m| m.created_at);
                        self.chats.insert(new_key.clone(), c);
                        self.active_chat_id = Some(new_key.clone());
                        new_key
                    }
                } else {
                    self.create_temp_chat(&text, &ui_atts)
                }
            } else {
                let new_key = format!("tmp_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
                let title = title_from_message(&title_src);
                let mut c = UiChat::new_temp(new_key.clone(), title, self.model.clone());
                c.push_user_message_with_attachments(&text, &ui_atts);
                c.push_assistant_placeholder();
                self.chats.insert(new_key.clone(), c);
                self.active_chat_id = Some(new_key.clone());
                // A message sent from the Motes page stays in the chat-style
                // Motes view; every other view switches to the chat.
                if self.view != View::Motes {
                    self.view = View::Chat;
                }
                new_key
            }
        };
        // If we reused a chat, append the new user/assistant turn.
        if let Some(chat) = self.chats.get_mut(&chat_key) {
            let already_added = chat
                .messages
                .last()
                .is_some_and(|m| m.role == crate::model::Role::Assistant && m.streaming && m.text.is_empty() && chat.streaming);
            if !already_added {
                chat.push_user_message_with_attachments(&text, &ui_atts);
                chat.push_assistant_placeholder();
            }
            if let Some(project) = in_project {
                chat.project_id = project;
            }
            chat.error = None;
            chat.limit = None;
            chat.needs_setup = None;
            chat.last_send = Some((text.clone(), atts.clone()));
            chat.updated_at = chrono::Utc::now().timestamp_millis();
        }

        self.streaming_keys.insert(chat_key.clone());
        self.stream_follow = true;
        self.scroll.scroll_to_bottom();
        // Repaint once the thinking-reveal grace period elapses, so a fresh
        // reply doesn't flash a thinking indicator the instant it's sent.
        self.thinking_reveal_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(crate::app::THINKING_REVEAL_MS))
                .await;
            let _ = this.update(cx, |root, cx| {
                if root.has_active_stream() {
                    cx.notify();
                }
            });
        }));
        self.show_model_picker = false;
        self.preset_menu_open = false;
        self.crew_menu_open = false;
        self.hover_msg = None;
        if let Some(c) = self.chats.get_mut(&chat_key) {
            c.streaming = true;
        }
        self.todo_collapsed = None;
        self.todo_collapsed_chat = Some(chat_key.clone());
        if from_landing {
            self.start_landing_exit(cx);
        }
        // Show temp chats in the sidebar immediately.
        self.set_chat_summaries(self.chat_summaries.iter().map(summary_to_json).collect());

        // Stream the real reply from the local engine (`POST /api/chat/stream`).
        // New chats omit `chat_id`; the server creates the chat and sends a
        // `chat` event with its id, which rekeys the temporary UI row.
        let chat_server_id = self.chats.get(&chat_key).and_then(|c| c.server_id.clone());
        let project_id = self
            .chats
            .get(&chat_key)
            .map(|c| c.project_id.clone())
            .unwrap_or_default();
        let is_new_chat = chat_server_id.is_none();
        let mut body = json!({
            "run_id": uuid::Uuid::new_v4().to_string(),
            "message": text,
            "plan_mode": self.prefs.plan_mode,
            "auto_approve_destructive": self.prefs.auto_approve_destructive,
            // Enables the native create_artifact tool on supported model
            // families (OpenCode / Claude); other models keep prompt blocks.
            "artifact_mode": true,
            "web_search_enabled": self.prefs.web_search,
            "effort": self.prefs.effort.clone(),
        });
        if !atts.is_empty() {
            body["attachments"] = json!(crate::attach::send_list(&atts));
        }
        if let Some(id) = chat_server_id {
            body["chat_id"] = json!(id);
        }
        if is_new_chat {
            body["new_chat_title"] = json!(title_from_message(&title_src));
        }
        // A party conversation carries its party id; the sidecar lets each
        // active member (or only those @mentioned) answer in turn. Otherwise a
        // chat started from (or bound to) a mote carries the mote's id so the
        // sidecar adds its voice + standing focus and logs activity.
        if let Some(party_id) = self
            .pending_party_id
            .take()
            .or_else(|| self.party_session.clone())
        {
            body["mote_party_id"] = json!(party_id.clone());
            if is_new_chat {
                let party_name = self
                    .motes
                    .get("parties")
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .find(|p| p.get("id").and_then(Value::as_str) == Some(party_id.as_str()))
                    })
                    .and_then(|p| p.get("name").and_then(Value::as_str))
                    .unwrap_or("Mote party")
                    .to_string();
                body["new_chat_title"] = json!(party_name);
            }
        } else if let Some(mote_id) = self.pending_mote_id.take().or_else(|| self.mote_session.clone()) {
            body["mote_id"] = json!(mote_id);
            if is_new_chat {
                let mote_name = self
                    .motes
                    .get("motes")
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .find(|m| m.get("id").and_then(Value::as_str) == Some(mote_id.as_str()))
                    })
                    .and_then(|m| m.get("name").and_then(Value::as_str))
                    .unwrap_or("Mote")
                    .to_string();
                body["new_chat_title"] = json!(format!("Chat with {mote_name}"));
            }
        }
        if !project_id.is_empty() {
            body["project_id"] = json!(project_id);
        }
        if !self.model.is_empty() {
            body["model"] = json!(self.model.clone());
        }
        if let Some(crew) = self.crew_selected_id.as_ref().filter(|s| !s.is_empty()) {
            body["crew_id"] = json!(crew);
        }

        let api = self.api.clone();
        let tx = self.tx.clone();
        let key = chat_key.clone();
        self.stream_seq.remove(&chat_key);
        let handle = runtime().spawn(crate::stream_run::run(api, tx, key, crate::stream_run::Start::Post(body)));
        self.stream_tasks
            .insert(chat_key.clone(), handle.abort_handle());
        cx.notify();
    }

    fn on_edit_event(
        this: &mut Root,
        _entity: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Root>,
    ) {
        if let InputEvent::PressEnter { shift: false, .. } = event {
            this.save_edit(window, cx);
        }
    }

    fn server_chat_id(&self, key: &str) -> Option<String> {
        self.chats
            .get(key)
            .and_then(|c| c.server_id.clone())
            .or_else(|| (!key.starts_with("tmp_")).then(|| key.to_string()))
    }

    /// Opens the inline editor on a sent message, with its text in it.
    pub(crate) fn start_edit(&mut self, chat_key: &str, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.resolve_chat_key(chat_key);
        if self.is_chat_streaming(&key) {
            self.toast("Wait for the reply to finish, or press Stop, then edit.");
            return cx.notify();
        }
        let Some(msg) = self.chats.get(&key).and_then(|c| c.messages.get(idx)).filter(|m| m.role == crate::model::Role::User) else {
            return;
        };
        let text = msg.text.clone();
        self.edit_input.update(cx, |st, cx| st.set_value(text, window, cx));
        self.editing_msg = Some((key, idx));
        self.edit_input.update(cx, |st, cx| st.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_msg = None;
        cx.notify();
    }

    /// Save an edit: roll the stored chat back to before that message, cut
    /// it and everything after it here, then send the new text as a fresh turn.
    pub(crate) fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, idx)) = self.editing_msg.clone() else { return };
        let new_text = self.edit_input.read(cx).value().trim().to_string();
        if new_text.is_empty() {
            return;
        }
        let Some(chat) = self.chats.get(&key) else { return };
        let Some(msg) = chat.messages.get(idx).filter(|m| m.role == crate::model::Role::User) else {
            self.editing_msg = None;
            return cx.notify();
        };
        if self.is_chat_streaming(&key) {
            self.toast("Wait for the reply to finish, or press Stop, then edit.");
            return cx.notify();
        }
        let (old_id, old_text, user_index) = (msg.id.clone(), msg.text.clone(), chat.user_index_at(idx));
        let chat_id = self.server_chat_id(&key);
        let api = self.api.clone();
        self.editing_msg = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = match chat_id {
                Some(id) => {
                    let (text, mid) = (old_text.clone(), old_id.clone());
                    runtime()
                        .spawn(async move { api.rewind_message(&id, &mid, user_index, &text).await })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| api_error_text(&e)))
                        .map(|v| v.get("success").and_then(Value::as_bool) == Some(true))
                }
                None => Ok(true),
            };
            let _ = this.update_in(cx, |root, window, cx| {
                if !matches!(res, Ok(true)) {
                    root.toast("Couldn't edit that message. Reopen the chat and try again.");
                    return cx.notify();
                }
                let Some(chat) = root.chats.get_mut(&key) else { return };
                if !chat.cut_from_user(idx) {
                    return;
                }
                root.send_keeping_draft(&new_text, window, cx);
            });
        })
        .detach();
    }

    /// Regenerate the reply at `idx`: drop it (and anything after), keep the
    /// question, and ask again.
    pub(crate) fn regenerate_reply(&mut self, chat_key: &str, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.resolve_chat_key(chat_key);
        if self.is_chat_streaming(&key) {
            return;
        }
        let Some(chat) = self.chats.get(&key) else { return };
        let Some((u, uid, utext)) = chat.clone().cut_reply(idx) else { return };
        let user_index = chat.user_index_at(u);
        let chat_id = self.server_chat_id(&key);
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = match chat_id {
                Some(id) => {
                    let text = utext.clone();
                    runtime()
                        .spawn(async move {
                            // A not-yet-saved id can't be found by id: find it by position.
                            if uid.is_empty() || uid.starts_with("local_") {
                                api.rewind_message(&id, &uid, user_index, &text).await
                            } else {
                                api.truncate_message(&id, &uid, &text).await
                            }
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| api_error_text(&e)))
                        .map(|v| v.get("success").and_then(Value::as_bool) == Some(true))
                }
                None => Ok(true),
            };
            let _ = this.update_in(cx, |root, window, cx| {
                if !matches!(res, Ok(true)) {
                    root.toast("Couldn't regenerate that reply. Reopen the chat and try again.");
                    return cx.notify();
                }
                let Some(chat) = root.chats.get_mut(&key) else { return };
                // In a normal chat the question goes too: sending it again adds it back.
                let Some((u, id, text)) = chat.cut_reply(idx) else { return };
                if !chat.crew_ids.is_empty() {
                    // The members answer the message that is already there.
                    chat.messages.truncate(u + 1);
                    return root.group_answer(&key, id, cx);
                }
                chat.messages.truncate(u);
                root.send_keeping_draft(&text, window, cx);
            });
        })
        .detach();
    }

    /// Sends `text` without losing what was typed in the composer.
    pub(crate) fn send_keeping_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.composer_text(cx);
        self.send_prompt(text, window, cx);
        if !draft.trim().is_empty() {
            self.set_composer_text(&draft, window, cx);
        }
    }

    /// Retry after a failed reply. If the backend is still running it, pick
    /// that run back up; otherwise send the message again.
    pub(crate) fn retry_reply(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)) else { return };
        let chat_id = self.server_chat_id(&key);
        let Some(chat) = self.chats.get_mut(&key) else { return };
        // Send what was really sent (typed text + the same files), not the
        // bubble text with its `[Attached: x]` lines.
        let (text, atts) = crate::attach::retry_parts(chat.last_send.as_ref(), text);
        // The error goes at once, so a second click can't send twice.
        let error = chat.error.take();
        chat.limit = None;
        let setup = chat.needs_setup.take();
        let failed = chat.messages.iter().rposition(|m| m.role == crate::model::Role::User).map(|u| {
            let m = &chat.messages[u];
            (m.id.clone(), m.text.clone(), chat.user_index_at(u))
        });
        if let (false, Some((id, ..))) = (chat.crew_ids.is_empty(), &failed) {
            // The members answer the message that is already there.
            let id = id.clone();
            return self.group_answer(&key, id, cx);
        }
        chat.status = Some("Trying again…".into());
        let after = self.stream_seq.get(&key).copied().unwrap_or(-1);
        let (api, backend) = (self.api.clone(), self.backend.clone());
        cx.spawn_in(window, async move |this, cx| {
            let probe = chat_id.clone();
            let live = runtime()
                .spawn(async move {
                    // Trying again is no use while the backend is down.
                    backend.ensure().await;
                    let Some(id) = probe else { return false };
                    if crate::stream_run::is_live(&api, &id, after).await {
                        return true;
                    }
                    // The failed try may be saved already: sending again would
                    // save the message twice. Nothing saved is fine too.
                    if let Some((uid, shown, at)) = failed {
                        let _ = api.rewind_message(&id, &uid, at, &shown).await;
                    }
                    false
                })
                .await
                .unwrap_or(false);
            let _ = this.update_in(cx, |root, window, cx| {
                let here = root.active_chat_id.as_deref().map(|k| root.resolve_chat_key(k)).as_ref() == Some(&key);
                let Some(chat) = root.chats.get_mut(&key) else { return };
                chat.status = None;
                if let (true, Some(chat_id)) = (live, chat_id) {
                    root.attach_stream(&key, chat_id, after);
                    root.stream_follow = true;
                } else if here {
                    chat.drop_failed_turn();
                    let typed = std::mem::replace(&mut root.attachments, atts);
                    root.send_keeping_draft(&text, window, cx);
                    root.attachments.extend(typed);
                } else {
                    // Another chat is open now: sending would put the message there.
                    chat.error = error;
                    chat.needs_setup = setup;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Follows a reply the backend is already writing, after event `after`.
    fn attach_stream(&mut self, key: &str, chat_id: String, after: i64) {
        if let Some(chat) = self.chats.get_mut(key) {
            chat.error = None;
            chat.limit = None;
            chat.needs_setup = None;
            chat.streaming = true;
            if let Some(msg) = chat.messages.last_mut().filter(|m| m.role == crate::model::Role::Assistant) {
                msg.error = None;
                msg.streaming = true;
            }
        }
        self.streaming_keys.insert(key.to_string());
        let start = crate::stream_run::Start::Attach { chat_id, after };
        let handle = runtime().spawn(crate::stream_run::run(self.api.clone(), self.tx.clone(), key.to_string(), start));
        self.stream_tasks.insert(key.to_string(), handle.abort_handle());
    }

    fn create_temp_chat(&mut self, text: &str, attachments: &[UiAttachment]) -> String {
        let new_key = format!("tmp_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
        let title_src = if text.is_empty() {
            attachments.first().map(|a| a.name.clone()).unwrap_or_default()
        } else {
            text.to_string()
        };
        let mut c = UiChat::new_temp(new_key.clone(), title_from_message(&title_src), self.model.clone());
        c.push_user_message_with_attachments(text, attachments);
        c.push_assistant_placeholder();
        self.chats.insert(new_key.clone(), c);
        self.active_chat_id = Some(new_key.clone());
        self.view = View::Chat;
        new_key
    }

    /// Forks the chat at (and including) an assistant reply and opens the copy.
    /// Plays a split transition on the source thread, then a merge-in on the new chat.
    pub fn fork_from_message(&mut self, chat_key: &str, idx: usize, message_id: &str, cx: &mut Context<Self>) {
        let key = self.resolve_chat_key(chat_key);
        let server_id = self
            .chats
            .get(&key)
            .and_then(|c| c.server_id.clone())
            .or_else(|| (!key.starts_with("tmp_")).then(|| key.clone()));
        let Some(chat_id) = server_id else {
            self.toast("Couldn't fork this chat yet.");
            return;
        };
        if message_id.is_empty() || message_id.starts_with("local_") {
            self.toast("Couldn't fork this reply yet. Try again in a moment.");
            return;
        }
        // Start the split immediately; the result waits for the split to finish.
        self.fork_seq = self.fork_seq.wrapping_add(1);
        let seq = self.fork_seq;
        self.fork_split = Some((key.clone(), idx));
        self.fork_merge = None;
        self.fork_pending = None;
        self.fork_split_done = false;
        self.fork_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(FORK_SPLIT_MS))
                .await;
            let _ = this.update(cx, |root, cx| {
                if root.fork_seq == seq && root.fork_split.is_some() {
                    root.fork_split_done = true;
                    root.maybe_commit_fork(seq, cx);
                }
            });
        }));
        let api = self.api.clone();
        let tx = self.tx.clone();
        let mid = message_id.to_string();
        runtime().spawn(async move {
            let result = api.fork_chat(&chat_id, &mid).await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::ChatForked { seq, result }).await;
        });
        cx.notify();
    }

    fn abort_fork(&mut self, msg: Option<String>, cx: &mut Context<Self>) {
        self.fork_split = None;
        self.fork_pending = None;
        self.fork_split_done = false;
        self.fork_task = None;
        if let Some(m) = msg {
            self.toast(m);
        }
        cx.notify();
    }

    /// Switches to the forked chat once both the split animation has elapsed and
    /// the server has returned the copy.
    fn maybe_commit_fork(&mut self, seq: u64, cx: &mut Context<Self>) {
        if seq != self.fork_seq || !self.fork_split_done {
            return;
        }
        let Some(chat_val) = self.fork_pending.clone() else { return };
        let Some((source_key, _)) = self.fork_split.clone() else {
            self.fork_pending = None;
            return;
        };
        let active_key = self.active_chat_id.as_deref().map(|id| self.resolve_chat_key(id));
        if active_key.as_deref() != Some(source_key.as_str()) {
            // The person moved to another chat while the fork was in flight.
            self.abort_fork(None, cx);
            return;
        }
        let id = chat_val.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            self.abort_fork(Some("Couldn't fork this chat.".into()), cx);
            return;
        }
        let ui = UiChat::from_json(&chat_val);
        self.chats.insert(id.clone(), ui);
        self.active_chat_id = Some(id.clone());
        self.view = View::Chat;
        self.hover_msg = None;
        self.chat_export_open = false;
        self.chat_versions_open = false;
        self.landing_exiting = false;
        self.fork_split = None;
        self.fork_pending = None;
        self.fork_split_done = false;
        self.fork_merge = Some((id, seq));
        self.stream_follow = true;
        self.scroll.scroll_to_bottom();
        self.spawn_refresh_chats();
        // Clear the merge marker once its entrance animation has finished so
        // revisiting the chat later does not replay it.
        self.fork_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(FORK_MERGE_MS + 90))
                .await;
            let _ = this.update(cx, |root, cx| {
                if root.fork_seq == seq && root.fork_merge.as_ref().is_some_and(|(_, s)| *s == seq) {
                    root.fork_merge = None;
                    root.fork_task = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// The thumbs-down under a reply: marks it, and opens the form that tells the zWork team.
    pub fn flag_bad_response(&mut self, chat_key: &str, idx: usize, message_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.resolve_chat_key(chat_key);
        let Some(chat) = self.chats.get_mut(&key) else { return };
        let Some(msg) = chat.messages.get_mut(idx) else { return };
        let reply = (crate::ui_blocks::written_out(&msg.text), msg.meta.clone().unwrap_or_default());
        if msg.feedback.as_deref() == Some("bad") {
            return self.report_open(Some(reply), window, cx);
        }
        msg.feedback = Some("bad".into());
        let chat_id = chat.server_id.clone().unwrap_or(key);
        let model = self.model.clone();
        let api = self.api.clone();
        let mid = message_id.to_string();
        runtime().spawn(async move {
            let _ = api
                .telemetry_event(
                    "feedback_bad",
                    json!({ "chat_id": chat_id, "message_id": mid, "model": model }),
                )
                .await;
        });
        self.report_open(Some(reply), window, cx);
    }

    pub fn stop_stream(&mut self, cx: &mut Context<Self>) {
        // Stop the chat in front of the user (fallback: any active stream).
        let key = self
            .active_chat_id
            .as_deref()
            .map(|k| self.resolve_chat_key(k))
            .filter(|k| self.streaming_keys.contains(k))
            .or_else(|| self.streaming_keys.iter().next().cloned());
        let Some(key) = key else { return };
        let server_id = self.chats.get(&key).and_then(|c| c.server_id.clone()).or_else(|| (!key.starts_with("tmp_")).then(|| key.clone()));
        self.streaming_keys.remove(&key);
        let waiting = self.chats.get_mut(&key).map(UiChat::cut_short).unwrap_or_default();
        if let Some(id) = server_id {
            if let Some(handle) = self.stream_tasks.remove(&key) {
                handle.abort();
            }
            self.tell_backend_to_stop(id, waiting);
        } else {
            // The backend hasn't named this chat yet, so it can't be told to
            // stop. Keep listening for the name (AppEvent::Stream does the rest).
            self.stop_wanted.insert(key.clone());
        }
        // Stopping mid-reply settles the globe the same way a finished reply does.
        self.start_globe_linger(&key, cx);
        cx.notify();
    }

    /// Stops the run and puts the messages that were waiting for it back in the
    /// message box: the backend's list, or ours when it can't be reached.
    fn tell_backend_to_stop(&self, id: String, waiting: Vec<String>) {
        let (api, tx) = (self.api.clone(), self.tx.clone());
        let motes = self.view == View::Motes;
        runtime().spawn(async move {
            let back = api.stop_chat(&id).await.map_or(waiting, |v| crate::model::handed_back(&v)).join("\n\n");
            if !back.trim().is_empty() {
                let _ = tx.send(if motes { AppEvent::MoteResendText(back) } else { AppEvent::ComposerRestore { key: id, text: back } }).await;
            }
        });
    }

    fn give_back(&self, key: &str, texts: &[String]) {
        if !texts.is_empty() {
            let back = AppEvent::ComposerRestore { key: key.to_string(), text: texts.join("\n\n") };
            let _ = self.tx.try_send(back);
        }
    }

    pub fn answer_question(&mut self, answer: &str, cx: &mut Context<Self>) {
        let Some(key) = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)) else { return };
        let Some(chat) = self.chats.get_mut(&key) else { return };
        let Some(q) = chat.pending_question.take() else { return };
        if let Some(m) = chat.messages.last_mut() {
            m.streaming = false;
        }
        chat.push_user_message(answer);
        chat.push_assistant_placeholder();
        let qid = q.id.clone();
        let chat_id = chat.server_id.clone().unwrap_or_else(|| key.clone());
        let api = self.api.clone();
        let tx = self.tx.clone();
        let answer = answer.to_string();
        runtime().spawn(async move {
            if let Err(e) = api.answer_question(&chat_id, qid.as_deref(), &answer).await {
                let _ = tx.send(AppEvent::Toast(format!("Couldn't send the answer: {}", api_error_text(&e)))).await;
            }
        });
        self.stream_follow = true;
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// "Edit automatically": file changes go through, everything else still asks.
    pub(crate) fn allow_file_changes(&mut self, key: &str) {
        if self.prefs.mode() != "edit" {
            return;
        }
        let Some(chat) = self.chats.get_mut(key) else { return };
        for gate in chat.take_gates_for_file_changes() {
            self.answer_gate(key, gate, true);
        }
    }

    fn answer_gate(&self, key: &str, gate: crate::model::PendingGate, approve: bool) {
        let chat_id = self.server_chat_id(key).unwrap_or_else(|| key.to_string());
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            if let Err(e) = api.resolve_gate(&chat_id, &gate.gate_id, approve).await {
                let _ = tx.send(AppEvent::Toast(format!("Couldn't send the decision: {}", api_error_text(&e)))).await;
            }
        });
    }

    pub fn resolve_gate(&mut self, approve: bool, cx: &mut Context<Self>) {
        let Some(key) = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)) else { return };
        let Some(gate) = self.chats.get_mut(&key).and_then(|c| c.take_gate()) else { return };
        self.answer_gate(&key, gate, approve);
        cx.notify();
    }

    pub fn delete_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        let key = self.resolve_chat_key(id);
        if let Some(handle) = self.stream_tasks.remove(&key) {
            handle.abort();
        }
        self.streaming_keys.remove(&key);
        self.finished_notices.remove(&key);
        let api = self.api.clone();
        let tx = self.tx.clone();
        let id_owned = id.to_string();
        runtime().spawn(async move {
            let _ = api.delete_chat(&id_owned).await;
            let _ = tx.send(AppEvent::ChatDeleted { id: id_owned }).await;
        });
        cx.notify();
    }

    /// Puts a chat in a project; an empty `project_id` takes it out of the one it is in.
    pub fn move_chat(&mut self, id: &str, project_id: String, cx: &mut Context<Self>) {
        let Some(id) = self.server_chat_id(&self.resolve_chat_key(id)) else {
            self.toast("That chat is still starting. Try again in a moment.");
            return cx.notify();
        };
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let r = match api.patch(&format!("/api/chats/{id}"), json!({ "project_id": project_id })).await {
                Ok(v) => crate::ui::views::crew::answer_error(&v).map_or(Ok(()), Err),
                Err(e) => Err(api_error_text(&e)),
            };
            let _ = tx
                .send(match r {
                    Ok(()) => AppEvent::ChatMoved { id, project_id },
                    Err(e) => AppEvent::Toast(format!("Couldn't move that chat: {e}")),
                })
                .await;
        });
    }

    pub fn rename_chat(&mut self, id: &str, title: &str, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        let id_owned = id.to_string();
        let title_owned = title.to_string();
        runtime().spawn(async move {
            if api.rename_chat(&id_owned, &title_owned).await.is_ok() {
                let _ = tx.send(AppEvent::Toast("Renamed".into())).await;
                // A list fetched before the rename landed would put the old name back.
                if let Ok(v) = api.list_chats().await {
                    let list = v.get("chats").and_then(Value::as_array).cloned().unwrap_or_default();
                    let _ = tx.send(AppEvent::ChatsList(list)).await;
                }
            }
        });
        if let Some(chat) = self.chats.get_mut(id) {
            chat.title = title.to_string();
        }
        if let Some(s) = self.chat_summaries.iter_mut().find(|c| c.id == id) {
            s.title = title.to_string();
        }
        cx.notify();
    }

    // --- profile picture ---

    /// Custom profile picture path, if one is set and still exists on disk.
    pub fn avatar_file(&self) -> Option<std::path::PathBuf> {
        let raw = self.prefs.avatar_path.trim();
        if raw.is_empty() {
            return None;
        }
        let path = std::path::PathBuf::from(raw);
        if path.is_file() {
            Some(path)
        } else {
            None
        }
    }

    fn cleanup_avatar_file(raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let path = std::path::PathBuf::from(trimmed);
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        // Only delete files we created in app data, never the user's original.
        if name.starts_with("avatar-") {
            let _ = std::fs::remove_file(&path);
        }
    }

    /// Opens the native file picker through GPUI's platform dialog (owned and
    /// run off the UI thread) and attaches what was chosen once it closes.
    pub fn choose_attachments(&mut self, cx: &mut Context<Self>) {
        if self.attachment_picking {
            return;
        }
        self.attachment_picking = true;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach files".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths,
                _ => Vec::new(),
            };
            let _ = this.update(cx, |root, cx| {
                root.attachment_picking = false;
                if !picked.is_empty() {
                    root.attach_paths(picked, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads each file, shows its chip, and uploads it through `/api/uploads`.
    pub fn attach_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.file_drag_over = false;
        for path in paths {
            let api = self.api.clone();
            let tx = self.tx.clone();
            let id = uuid::Uuid::new_v4().simple().to_string();
            // Show a chip right away (no path yet), so Send waits for it.
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
            self.attachments.push(crate::attach::Attachment {
                id: id.clone(),
                mime: crate::attach::mime_for(&name).to_string(),
                name,
                kind: "file".into(),
                size: 0,
                path: None,
                data_url: None,
            });
            cx.notify();
            runtime().spawn(async move {
                let p = path.clone();
                let id2 = id.clone();
                let prepared = tokio::task::spawn_blocking(move || crate::attach::prepare(&p, &id2)).await;
                let (chip, item) = match prepared {
                    Ok(Ok(v)) => v,
                    Ok(Err(msg)) => return drop(tx.send(AppEvent::AttachUploaded { id, result: Err(msg) }).await),
                    Err(_) => return drop(tx.send(AppEvent::AttachUploaded { id, result: Err("That file couldn't be read.".into()) }).await),
                };
                let _ = tx.send(AppEvent::AttachAdded(chip)).await;
                let result = match api.post("/api/uploads", json!({ "files": [item] })).await {
                    Ok(v) => v
                        .pointer("/files/0/path")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| "That file couldn't be uploaded.".to_string()),
                    Err(e) => Err(api_error_text(&e)),
                };
                let _ = tx.send(AppEvent::AttachUploaded { id, result }).await;
            });
        }
    }

    /// Opens a native image picker (GPUI's platform dialog, off the UI
    /// thread), then shows the full-screen crop editor on the next render.
    pub fn choose_avatar(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a profile picture".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                _ => None,
            };
            if let Some(path) = picked {
                let _ = this.update(cx, |root, cx| {
                    root.pending_avatar_pick = Some(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Decodes the picked image and opens the full-screen crop editor.
    pub fn begin_avatar_crop(&mut self, path: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let decoded = match image::open(&path) {
            Ok(img) => img,
            Err(_) => {
                self.toast("That file doesn't look like a supported image.");
                cx.notify();
                return;
            }
        };
        // Keep the working copy a sensible size for smooth previewing/cropping.
        let img = if decoded.width() > 2048 || decoded.height() > 2048 {
            decoded.thumbnail(2048, 2048)
        } else {
            decoded
        };
        let preview = if img.width() > 720 || img.height() > 720 {
            img.thumbnail(720, 720)
        } else {
            img.clone()
        };
        let mut crop = AvatarCropState {
            src: path,
            image: img,
            preview,
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag_last: None,
            preview_path: None,
            preview_seq: 0,
            last_preview: None,
        };
        Self::refresh_avatar_crop_preview(&mut crop, true);
        self.avatar_crop = Some(crop);
        if (self.avatar_zoom_slider.read(cx).value().end() - 1.0).abs() > 0.001 {
            self.avatar_zoom_slider
                .update(cx, |state, cx| state.set_value(1.0, window, cx));
        }
        cx.notify();
    }

    /// Removes the temporary circular preview PNG owned by the crop state.
    fn cleanup_avatar_crop_preview(crop: &mut AvatarCropState) {
        if let Some(path) = crop.preview_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Renders the current crop window into a circular-alpha PNG for the
    /// preview. `force` bypasses the drag throttle.
    fn refresh_avatar_crop_preview(crop: &mut AvatarCropState, force: bool) {
        if !force
            && crop
                .last_preview
                .is_some_and(|t| t.elapsed() < Duration::from_millis(16))
        {
            return;
        }
        let stage = AVATAR_STAGE;
        let iw = crop.preview.width();
        let ih = crop.preview.height();
        let (_, _, left, top) = avatar_crop_layout(iw, ih, crop.zoom, crop.pan, stage);
        let base = stage / iw.min(ih) as f32;
        let scale = (base * crop.zoom.clamp(1.0, 3.0)).max(0.0001);
        let side_src = stage / scale;
        let cx_src = (stage * 0.5 - left) / scale;
        let cy_src = (stage * 0.5 - top) / scale;
        let side_px = (side_src.round() as u32).clamp(1, iw.min(ih));
        let x0 = ((cx_src - side_src * 0.5).round().max(0.0) as u32).min(iw - side_px);
        let y0 = ((cy_src - side_src * 0.5).round().max(0.0) as u32).min(ih - side_px);
        let out = 256u32;
        let mut rgba = crop
            .preview
            .crop_imm(x0, y0, side_px, side_px)
            .resize_exact(out, out, image::imageops::FilterType::Triangle)
            .to_rgba8();
        let r = out as f32 * 0.5;
        for y in 0..out {
            for x in 0..out {
                let dx = x as f32 + 0.5 - r;
                let dy = y as f32 + 0.5 - r;
                let dist = (dx * dx + dy * dy).sqrt();
                // One-pixel antialiased circular edge.
                let a = (r - dist + 0.5).clamp(0.0, 1.0);
                let px = rgba.get_pixel_mut(x, y);
                px[3] = ((px[3] as f32) * a).round().clamp(0.0, 255.0) as u8;
            }
        }
        let seq = crop.preview_seq.wrapping_add(1);
        let path = std::env::temp_dir().join(format!(
            "zwork-avatar-crop-{}-{}.png",
            std::process::id(),
            seq
        ));
        if rgba.save(&path).is_ok() {
            if let Some(old) = crop.preview_path.replace(path) {
                let _ = std::fs::remove_file(old);
            }
            crop.preview_seq = seq;
            crop.last_preview = Some(Instant::now());
        }
    }

    /// Dismisses the crop editor without changing the profile picture.
    pub fn cancel_avatar_crop(&mut self, cx: &mut Context<Self>) {
        if let Some(mut crop) = self.avatar_crop.take() {
            Self::cleanup_avatar_crop_preview(&mut crop);
            cx.notify();
        }
    }

    /// Applies a zoom level from the slider / wheel, keeping the pan in bounds.
    pub(crate) fn set_avatar_crop_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let stage = AVATAR_STAGE;
        let Some(crop) = self.avatar_crop.as_mut() else { return };
        crop.zoom = zoom.clamp(1.0, 3.0);
        let (dw, dh, _, _) = avatar_crop_layout(crop.image.width(), crop.image.height(), crop.zoom, (0.0, 0.0), stage);
        let max_dx = ((dw - stage) * 0.5).max(0.0);
        let max_dy = ((dh - stage) * 0.5).max(0.0);
        crop.pan.0 = crop.pan.0.clamp(-max_dx, max_dx);
        crop.pan.1 = crop.pan.1.clamp(-max_dy, max_dy);
        Self::refresh_avatar_crop_preview(crop, true);
        cx.notify();
    }

    fn on_avatar_zoom_event(
        &mut self,
        _entity: Entity<SliderState>,
        event: &SliderEvent,
        cx: &mut Context<Self>,
    ) {
        let value = match event {
            SliderEvent::Change(v) | SliderEvent::Release(v) => v.end(),
        };
        self.set_avatar_crop_zoom(value, cx);
    }

    /// Drag-to-pan in the crop editor.
    pub(crate) fn avatar_crop_drag_start(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let _ = cx;
        if let Some(crop) = self.avatar_crop.as_mut() {
            crop.drag_last = Some((x, y));
        }
    }

    pub(crate) fn avatar_crop_drag_move(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let stage = AVATAR_STAGE;
        let Some(crop) = self.avatar_crop.as_mut() else { return };
        let Some((lx, ly)) = crop.drag_last else { return };
        crop.pan.0 += x - lx;
        crop.pan.1 += y - ly;
        crop.drag_last = Some((x, y));
        let (dw, dh, _, _) = avatar_crop_layout(crop.image.width(), crop.image.height(), crop.zoom, crop.pan, stage);
        let max_dx = ((dw - stage) * 0.5).max(0.0);
        let max_dy = ((dh - stage) * 0.5).max(0.0);
        crop.pan.0 = crop.pan.0.clamp(-max_dx, max_dx);
        crop.pan.1 = crop.pan.1.clamp(-max_dy, max_dy);
        Self::refresh_avatar_crop_preview(crop, false);
        cx.notify();
    }

    pub(crate) fn avatar_crop_drag_end(&mut self, cx: &mut Context<Self>) {
        if let Some(crop) = self.avatar_crop.as_mut() {
            crop.drag_last = None;
            Self::refresh_avatar_crop_preview(crop, true);
        }
        cx.notify();
    }

    /// Crops the chosen region to a square 256px PNG and uses it as the avatar.
    pub fn save_avatar_crop(&mut self, cx: &mut Context<Self>) {
        let Some(mut crop) = self.avatar_crop.take() else { return };
        Self::cleanup_avatar_crop_preview(&mut crop);
        let iw = crop.image.width();
        let ih = crop.image.height();
        let stage = AVATAR_STAGE;
        let (_, _, left, top) = avatar_crop_layout(iw, ih, crop.zoom, crop.pan, stage);
        let base = stage / iw.min(ih) as f32;
        let scale = (base * crop.zoom.clamp(1.0, 3.0)).max(0.0001);
        let side_src = stage / scale;
        let cx_src = (stage * 0.5 - left) / scale;
        let cy_src = (stage * 0.5 - top) / scale;
        let side_px = (side_src.round() as u32).clamp(1, iw.min(ih));
        let x0 = ((cx_src - side_src * 0.5).round().max(0.0) as u32).min(iw - side_px);
        let y0 = ((cy_src - side_src * 0.5).round().max(0.0) as u32).min(ih - side_px);
        let out = 256u32;
        let cropped = crop
            .image
            .crop_imm(x0, y0, side_px, side_px)
            .resize_exact(out, out, image::imageops::FilterType::Lanczos3);
        let dir = self
            .prefs_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(std::env::temp_dir);
        if std::fs::create_dir_all(&dir).is_err() {
            self.avatar_crop = Some(crop);
            self.toast("Couldn't open the profile picture folder.");
            cx.notify();
            return;
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let dest = dir.join(format!("avatar-{stamp}.png"));
        if cropped.save(&dest).is_err() {
            self.avatar_crop = Some(crop);
            self.toast("Couldn't save that picture — try another file.");
            cx.notify();
            return;
        }
        let old = std::mem::replace(&mut self.prefs.avatar_path, dest.to_string_lossy().to_string());
        self.prefs.save(&self.prefs_path);
        Self::cleanup_avatar_file(&old);
        self.toast("Profile picture updated");
        cx.notify();
    }

    /// Clears the custom profile picture and falls back to the initials badge.
    pub fn remove_avatar(&mut self, cx: &mut Context<Self>) {
        if self.prefs.avatar_path.trim().is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.prefs.avatar_path);
        self.prefs.save(&self.prefs_path);
        Self::cleanup_avatar_file(&old);
        self.toast("Profile picture removed");
        cx.notify();
    }

    // --- auth ---

    pub fn login_google(&mut self, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        self.auth_busy = true;
        self.auth_error = None;
        let cloud = self.cloud.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            match google_desktop_auth(&cloud).await {
                Ok(v) => {
                    let token = s(&v, "token");
                    let user = v.get("user").cloned().unwrap_or_else(|| json!({}));
                    if token.is_empty() {
                        let _ = tx.send(AppEvent::AuthError("Sign-in did not return a session. Try again.".into())).await;
                    } else {
                        let _ = tx.send(AppEvent::AuthSuccess { token, user }).await;
                    }
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::AuthError(e)).await;
                }
            }
        });
        cx.notify();
    }

    pub fn continue_local(&mut self, cx: &mut Context<Self>) {
        self.prefs.local_mode = true;
        self.prefs.save(&self.prefs_path);
        self.local_mode = true;
        self.user = None;
        self.auth_error = None;
        self.spawn_bootstrap();
        cx.notify();
    }

    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        let token = self.prefs.cloud_token.clone();
        let cloud = self.cloud.clone();
        let tx = self.tx.clone();
        if !token.is_empty() {
            runtime().spawn(async move {
                let _ = cloud.logout(&token).await;
                let _ = tx.send(AppEvent::SignedOut).await;
            });
        } else {
            let _ = tx.try_send(AppEvent::SignedOut);
        }
        cx.notify();
    }

    /// Asked and agreed to: see `settings_account`.
    pub fn delete_account(&mut self, cx: &mut Context<Self>) {
        let email = self.user.as_ref().map(|u| s(u, "email")).unwrap_or_default();
        if self.account_delete == AccountDelete::Running || email.is_empty() {
            return;
        }
        self.account_delete = AccountDelete::Running;
        let (cloud, token, tx) = (self.cloud.clone(), self.prefs.cloud_token.clone(), self.tx.clone());
        runtime().spawn(async move {
            let gone = cloud.delete_account(&token, &email).await;
            if let Err(e) = &gone {
                eprintln!("the account wasn't deleted: {e}");
            }
            let _ = tx.send(AppEvent::AccountDeleted(gone.is_ok())).await;
        });
        cx.notify();
    }

    pub fn complete_onboarding(&mut self, skip: bool, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        if skip {
            self.onboard_job = None;
        }
        let job = self.onboard_job.clone();
        runtime().spawn(async move {
            let res = if skip {
                api.onboard_skip().await
            } else {
                let answers = match job {
                    Some(j) => json!([{ "key": "job", "question": "What do you do?", "answer": j }]),
                    None => json!([]),
                };
                api.onboard_complete(json!({ "answers": answers, "credential": null, "telemetry_enabled": true })).await
            };
            let _ = tx.send(match res {
                Ok(_) => AppEvent::Onboarded,
                Err(e) => AppEvent::Toast(format!("Onboarding: {}", api_error_text(&e))),
            }).await;
        });
    }

    // --- settings ---

    pub fn save_provider_key(&mut self, credential: &str, key_entity: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let value = key_entity.read(cx).value().trim().to_string();
        if value.is_empty() {
            self.toast("Paste an API key first.");
            return;
        }
        let mut keys = serde_json::Map::new();
        keys.insert(credential.to_string(), json!(value));
        self.save_settings_and_models(json!({ "api_keys": keys }), None, cx);
        key_entity.update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    pub fn save_settings_only(&mut self, patch: Value, note: &str, cx: &mut Context<Self>) {
        self.save_settings_and_models(patch, Some(note.to_string()), cx);
    }

    fn save_settings_and_models(&mut self, patch: Value, note: Option<String>, cx: &mut Context<Self>) {
        self.settings_busy = true;
        self.settings_error = None;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let put = api.put_settings(patch).await;
            let (settings, providers) = tokio::join!(api.settings(), api.providers());
            let settings = match put {
                Ok(_) => settings.map_err(|e| api_error_text(&e)),
                Err(e) => Err(api_error_text(&e)),
            };
            let providers = providers.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::SettingsUpdated { settings, providers, note }).await;
        });
        cx.notify();
    }

    pub fn add_custom_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.cm_name.read(cx).value().trim().to_string();
        let model_id = self.cm_model_id.read(cx).value().trim().to_string();
        let credential = self.cm_credential.read(cx).value().trim().to_string();
        let base_url = self.cm_base_url.read(cx).value().trim().to_string();
        let api_key = self.cm_api_key.read(cx).value().trim().to_string();
        if model_id.is_empty() {
            self.toast("Enter the provider's model ID (e.g. gpt-5-mini).");
            return;
        }
        let credential = if credential.is_empty() { "openai".to_string() } else { credential };
        let shape = if credential == "anthropic" { "anthropic" } else { "openai" };
        // Save API key + base URL first if given, then the model.
        let mut patch = json!({});
        if !api_key.is_empty() {
            patch["api_keys"] = json!({ credential.clone(): api_key });
        }
        if !base_url.is_empty() {
            let mut cfg = serde_json::Map::new();
            cfg.insert("base_url".into(), json!(base_url));
            let mut pc = serde_json::Map::new();
            pc.insert(credential.clone(), Value::Object(cfg));
            patch["provider_config"] = Value::Object(pc);
        }
        let body = json!({
            "name": if name.is_empty() { model_id.clone() } else { name },
            "shape": shape,
            "credential": credential,
            "model_id": model_id,
            "base_url_override": base_url,
        });
        self.settings_busy = true;
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let mut err: Option<String> = None;
            if patch.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
                if let Err(e) = api.put_settings(patch).await {
                    err = Some(api_error_text(&e));
                }
            }
            if err.is_none() {
                if let Err(e) = api.upsert_custom_model(body).await {
                    err = Some(api_error_text(&e));
                }
            }
            let (settings, providers) = tokio::join!(api.settings(), api.providers());
            let (settings, providers) = match err {
                None => (settings.map_err(|e| api_error_text(&e)), providers.map_err(|e| api_error_text(&e))),
                Some(e) => (Err(e), Err(String::new())),
            };
            let note = if settings.is_ok() { Some("Model added".to_string()) } else { None };
            let _ = tx.send(AppEvent::SettingsUpdated { settings, providers, note }).await;
        });
        for ent in [&self.cm_name, &self.cm_model_id, &self.cm_base_url, &self.cm_api_key] {
            ent.update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    pub fn delete_custom_model(&mut self, id: &str, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        let id = id.to_string();
        runtime().spawn(async move {
            let _ = api.delete_custom_model(&id).await;
            let (settings, providers) = tokio::join!(api.settings(), api.providers());
            let _ = tx
                .send(AppEvent::SettingsUpdated {
                    settings: settings.map_err(|e| api_error_text(&e)),
                    providers: providers.map_err(|e| api_error_text(&e)),
                    note: Some("Model removed".into()),
                })
                .await;
        });
        cx.notify();
    }

    pub fn open_model_connect(&mut self, cx: &mut Context<Self>) {
        self.show_model_picker = false;
        self.preset_menu_open = false;
        self.crew_menu_open = false;
        self.mic_menu_open = false;
        self.effort_menu_open = false;
        self.model_connect_open = true;
        cx.notify();
    }

    pub fn close_model_connect(&mut self, cx: &mut Context<Self>) {
        self.model_connect_open = false;
        cx.notify();
    }

    pub fn set_default_model(&mut self, id: &str, cx: &mut Context<Self>) {
        let accepted = self.user.as_ref().and_then(|u| u.get("team_accepted")).and_then(Value::as_bool).unwrap_or(false);
        if id.starts_with(TEAM_PREFIX) && !accepted {
            self.show_model_picker = false;
            let id = id.to_string();
            self.ask_notice(
                crate::ui::page::Confirm {
                    title: "Before you use team models".into(),
                    body: "These models are for the zWork team to test. They run on NVIDIA's free trial service, \
                           and NVIDIA may use what you send them to train its models, so don't send anything private. \
                           We'll only ask once."
                        .into(),
                    keep: "Not now".into(),
                    confirm: "I understand".into(),
                    action: crate::ui::page::act(move |this, _, cx| this.accept_team_notice(id.clone(), cx)),
                },
                cx,
            );
            return;
        }
        self.model = id.to_string();
        // The pick belongs to the open chat, also before the next message is sent.
        if let Some(open) = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)) {
            if let Some(c) = self.chat_summaries.iter_mut().find(|c| c.id == open) {
                c.model = id.to_string();
            }
            if let Some(c) = self.chats.get_mut(&open) {
                c.model = id.to_string();
            }
        }
        self.prefs.model = id.to_string();
        self.prefs.save(&self.prefs_path);
        self.show_model_picker = false;
        self.crew_menu_open = false;
        self.save_settings_only(json!({ "default_model": id }), "Default model updated", cx);
    }
}

impl Root {
    /// Saves the team-model notice on the account, then picks the model.
    fn accept_team_notice(&mut self, id: String, cx: &mut Context<Self>) {
        let (cloud, token, tx) = (self.cloud.clone(), self.prefs.cloud_token.clone(), self.tx.clone());
        runtime().spawn(async move {
            let user = cloud.team_accept(&token).await.map_err(|e| match &e {
                // The cloud answers 403 with this word as the body.
                ApiError::Status { body, .. } if body.contains("team_access_required") => {
                    "Your account doesn't have team access. Pick another model.".to_string()
                }
                _ => "Couldn't save that. Try again in a moment.".to_string(),
            });
            let _ = tx.send(AppEvent::TeamNoticeSaved { id, user }).await;
        });
        cx.notify();
    }
}

fn title_from_message(text: &str) -> String {
    let single = text.lines().next().unwrap_or(text).trim();
    let mut t: String = single.chars().take(48).collect();
    if single.chars().count() > 48 {
        t.push('…');
    }
    if t.is_empty() { "New chat".into() } else { t }
}

fn summary_to_json(c: &ChatSummaryUi) -> Value {
    json!({
        "id": c.id, "title": c.title, "updated_at": c.updated_at, "created_at": c.created_at,
        "message_count": c.message_count, "model": c.model, "project_id": c.project_id,
        "kind": c.kind, "preview": c.preview,
    })
}

/// Sends a finished clip to the local whisper model. If the speech model is
/// still downloading on the backend (HTTP 409), reports progress under the
/// composer and retries until it is ready or the download fails.
async fn transcribe_dictation_when_ready(
    api: &Api,
    tx: &async_channel::Sender<AppEvent>,
    seq: u64,
    pcm: &[u8],
) -> Result<String, String> {
    loop {
        match api.transcribe_dictation(pcm, "en-US").await {
            Ok(v) => {
                if v.get("ok").and_then(Value::as_bool) == Some(true) {
                    return Ok(v
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string());
                }
                let err = v.get("error").and_then(Value::as_str).unwrap_or("").trim();
                return Err(if err.is_empty() {
                    "zWork couldn't turn that into text. Try again.".into()
                } else {
                    err.to_string()
                });
            }
            Err(ApiError::Status { status: 409, .. }) => {
                let mut note =
                    "Getting dictation ready to work offline: downloading the speech model, 190 MB, once.".to_string();
                if let Ok(st) = api.dictation_status().await {
                    if let Some(dl) = st.get("download") {
                        if dl.get("error").and_then(Value::as_str).is_some_and(|e| !e.is_empty()) {
                            return Err(
                                "The speech model didn't download. Check your connection, then try the mic again."
                                    .into(),
                            );
                        }
                        let done = dl.get("done").and_then(Value::as_u64).unwrap_or(0);
                        let total = dl.get("total").and_then(Value::as_u64).unwrap_or(0);
                        if total > 0 {
                            note = format!(
                                "Getting dictation ready to work offline: downloading the speech model, 190 MB, once. {}% done.",
                                (done.saturating_mul(100) / total).min(100)
                            );
                        }
                    }
                }
                let _ = tx.send(AppEvent::DictationNote { seq, note: Some(note) }).await;
                tokio::time::sleep(Duration::from_millis(900)).await;
            }
            Err(e) => {
                let msg = api_error_text(&e);
                if msg.contains("still downloading") {
                    tokio::time::sleep(Duration::from_millis(900)).await;
                    continue;
                }
                eprintln!("dictation transcribe failed: {msg}");
                return Err("zWork couldn't turn that into text. Try again.".into());
            }
        }
    }
}

const ROUTER_BASE: &str = "https://api.tryzwork.app/api";

/// The hosted lineup, same as the React app's `HOSTED_MODELS`.
/// Whether an older chat can go on with its model: still connected, and in the person's plan
/// (chatModel.ts `modelForChat`). Before the models have loaded, it gets the benefit of the doubt.
fn can_use_model(id: &str, models: &[Value], tier: Option<&str>) -> bool {
    let connected = models
        .iter()
        .any(|m| m.get("id").and_then(Value::as_str) == Some(id) && m.get("configured").and_then(Value::as_bool).unwrap_or(true));
    !id.is_empty() && !(id == "zwork-apex" && tier == Some("free")) && (models.is_empty() || connected)
}

const HOSTED_MODELS: [(&str, &str); 3] = [("zwork-auto", "zWork"), ("zwork-free", "zWork free"), ("zwork-apex", "Apex")];

/// Same default as the React app: "zwork-auto". Only when the user has none,
/// or it names a model that no longer exists; a model they picked is kept.
fn default_model_fix(current: &str, models: &[Value]) -> Option<&'static str> {
    let known = !current.is_empty() && models.iter().any(|m| m.get("id").and_then(Value::as_str) == Some(current));
    (!known).then_some("zwork-auto")
}

/// Writes the token, hosted models and (if missing) default model into the
/// engine, then returns fresh settings and providers. Any failed step is an Err.
async fn run_cloud_sync(api: &Api, token: &str, tier: &str, team: &[(String, String)]) -> Result<(Value, Value), String> {
    let e = |x: ApiError| api_error_text(&x);
    api.put_settings(json!({
        "api_keys": { "zwork_router": token },
        "provider_config": { "zwork_router": { "base_url": ROUTER_BASE } },
        "account_tier": tier,
    }))
    .await
    .map_err(e)?;
    for (id, name) in HOSTED_MODELS {
        api.upsert_custom_model(json!({
            "id": id,
            "name": name,
            "shape": "openai",
            "credential": "zwork_router",
            "model_id": id,
            "base_url_override": ROUTER_BASE,
        }))
        .await
        .map_err(e)?;
    }
    // Its own step, as in store.ts: a team model that won't save doesn't stop the rest.
    if let Err(err) = sync_team_models(api, team).await {
        eprintln!("team models: {err}");
    }
    let (mut settings, mut providers) = (api.settings().await.map_err(e)?, api.providers().await.map_err(e)?);
    let models = providers.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(id) = default_model_fix(&s(&settings, "default_model"), &models) {
        api.put_settings(json!({ "default_model": id })).await.map_err(e)?;
        settings = api.settings().await.map_err(e)?;
        providers = api.providers().await.map_err(e)?;
    }
    Ok((settings, providers))
}

const TEAM_PREFIX: &str = "zwork-team-";

/// Puts the account's team models in the engine and takes out the ones it no longer
/// lists (store.ts syncTeamModels). An empty `team` takes them all out, as on sign-out.
async fn sync_team_models(api: &Api, team: &[(String, String)]) -> Result<(), String> {
    let e = |x: ApiError| api_error_text(&x);
    let saved = api.custom_models().await.map_err(e)?;
    for id in stale_team_models(&saved, team) {
        api.delete_custom_model(&id).await.map_err(e)?;
    }
    for (id, name) in new_team_models(&saved, team) {
        api.upsert_custom_model(json!({
            "id": id,
            "name": name,
            "shape": "openai",
            "credential": "zwork_router",
            "model_id": id,
            "base_url_override": ROUTER_BASE,
        }))
        .await
        .map_err(e)?;
    }
    // A default that was taken out goes back to zWork.
    let settings = api.settings().await.map_err(e)?;
    let current = s(&settings, "default_model");
    if current.starts_with(TEAM_PREFIX) && !team.iter().any(|(id, _)| *id == current) {
        api.put_settings(json!({ "default_model": "zwork-auto" })).await.map_err(e)?;
    }
    Ok(())
}

/// Team models the engine doesn't have yet, or has under another name.
fn new_team_models<'a>(saved: &Value, team: &'a [(String, String)]) -> Vec<&'a (String, String)> {
    let have = saved.get("custom_models").and_then(Value::as_array).cloned().unwrap_or_default();
    team.iter()
        .filter(|(id, name)| !have.iter().any(|m| s(m, "id") == *id && s(m, "name") == *name))
        .collect()
}

/// The team models the cloud lists for this account, as (id, name). Only `zwork-team-` ids.
fn team_models(user: &Value) -> Vec<(String, String)> {
    user.get("team_models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m.get("id").and_then(Value::as_str)?.trim();
            let name = m.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).unwrap_or(id);
            id.starts_with(TEAM_PREFIX).then(|| (id.to_string(), name.to_string()))
        })
        .collect()
}

/// Saved team models (from `/api/custom-models`) that the account no longer lists.
fn stale_team_models(saved: &Value, team: &[(String, String)]) -> Vec<String> {
    saved
        .get("custom_models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("id").and_then(Value::as_str))
        .filter(|id| id.starts_with(TEAM_PREFIX) && !team.iter().any(|(t, _)| t == id))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod cloud_sync_tests {
    use super::{default_model_fix, new_team_models, stale_team_models, team_models};

    #[test]
    fn team_models_come_only_from_team_ids() {
        let user = json!({ "team_models": [
            { "id": "zwork-team-kimi", "name": "Kimi K3.1 Pro" },
            { "id": "zwork-team-glm", "name": " " },
            { "id": "gpt-x", "name": "Not a team model" },
            { "name": "No id" },
        ]});
        let want = vec![("zwork-team-kimi".to_string(), "Kimi K3.1 Pro".to_string()), ("zwork-team-glm".to_string(), "zwork-team-glm".to_string())];
        assert_eq!(team_models(&user), want);
        assert!(team_models(&json!({ "tier": "pro" })).is_empty());
    }

    #[test]
    fn an_older_chat_keeps_a_model_it_can_still_use() {
        let models = [json!({ "id": "zwork-apex", "configured": true }), json!({ "id": "mine" }), json!({ "id": "gone", "configured": false })];
        assert!(super::can_use_model("mine", &models, Some("free")));
        assert!(!super::can_use_model("gone", &models, Some("max")));
        assert!(!super::can_use_model("deleted", &models, Some("max")));
        assert!(!super::can_use_model("", &models, None));
        assert!(!super::can_use_model("zwork-apex", &models, Some("free")));
        assert!(super::can_use_model("zwork-apex", &models, Some("pro")));
        assert!(super::can_use_model("mine", &[], None), "the list hasn't loaded yet");
    }

    #[test]
    fn only_unlisted_team_models_are_removed() {
        let saved = json!({ "custom_models": [{ "id": "zwork-team-kimi" }, { "id": "zwork-team-old" }, { "id": "zwork-auto" }, { "id": "my-ollama" }] });
        let team = vec![("zwork-team-kimi".to_string(), "Kimi".to_string())];
        assert_eq!(stale_team_models(&saved, &team), vec!["zwork-team-old".to_string()]);
        assert_eq!(stale_team_models(&saved, &[]), vec!["zwork-team-kimi".to_string(), "zwork-team-old".to_string()]);
    }

    #[test]
    fn only_new_or_renamed_team_models_are_saved() {
        let saved = json!({ "custom_models": [{ "id": "zwork-team-kimi", "name": "Kimi" }, { "id": "zwork-team-glm", "name": "GLM 5" }] });
        let team = vec![("zwork-team-kimi".to_string(), "Kimi".to_string()), ("zwork-team-glm".to_string(), "GLM 5.3".to_string()), ("zwork-team-new".to_string(), "New".to_string())];
        let ids: Vec<&str> = new_team_models(&saved, &team).iter().map(|t| t.0.as_str()).collect();
        assert_eq!(ids, ["zwork-team-glm", "zwork-team-new"]);
    }
    use serde_json::{json, Value};

    fn models(ids: &[&str]) -> Vec<Value> {
        ids.iter().map(|i| json!({ "id": i })).collect()
    }

    #[test]
    fn empty_default_becomes_zwork_auto() {
        assert_eq!(default_model_fix("", &models(&["zwork-auto"])), Some("zwork-auto"));
    }

    #[test]
    fn gone_default_becomes_zwork_auto() {
        assert_eq!(default_model_fix("old-model", &models(&["zwork-auto"])), Some("zwork-auto"));
    }

    #[test]
    fn chosen_default_is_kept() {
        assert_eq!(default_model_fix("claude-x", &models(&["zwork-auto", "claude-x"])), None);
    }
}

pub fn api_error_text(e: &ApiError) -> String {
    match e {
        ApiError::Network(_) => "Can't reach the local zWork engine. Is it still starting?".into(),
        ApiError::Status { status, body } => {
            let msg = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| v.get("error").or_else(|| v.get("message")).and_then(Value::as_str).map(str::to_string));
            match msg {
                Some(m) => m,
                None => format!("Request failed (HTTP {status})."),
            }
        }
        other => other.to_string(),
    }
}

fn should_stop_party_stream(current: View, next: View, in_party: bool, streaming: bool) -> bool {
    current == View::Motes && next != View::Motes && in_party && streaming
}

// GPUI asks the system itself. Never start a program for this: on Windows, `reg`
// took 5 seconds, twice in every start, with the window frozen.
fn system_prefers_dark(cx: &App) -> bool {
    matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark)
}



#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn only_a_refusal_forgets_the_saved_sign_in() {
        use crate::api::ApiError;
        let status = |status| SavedSession::from_answer(Err(ApiError::Status { status, body: String::new() }));
        assert!(matches!(status(401), SavedSession::Refused(_)));
        assert!(matches!(status(403), SavedSession::Refused(_)));
        for other in [404, 429, 500, 502, 503] {
            assert!(matches!(status(other), SavedSession::Unknown), "{other}");
        }
        assert!(matches!(SavedSession::from_answer(Err(ApiError::Other("timed out".into()))), SavedSession::Unknown));
        assert!(matches!(SavedSession::from_answer(Ok(json!({"user":{"id":"u"}}))), SavedSession::Valid(u) if u["id"] == "u"));
    }

    #[test]
    fn leaving_a_streaming_party_stops_it() {
        for next in [View::Chat, View::Today, View::Notes] {
            assert!(should_stop_party_stream(View::Motes, next, true, true), "leaving for {next:?}");
        }
    }

    #[test]
    fn navigation_does_not_stop_an_inactive_or_non_party_stream() {
        assert!(!should_stop_party_stream(View::Motes, View::Motes, true, true));
        assert!(!should_stop_party_stream(View::Motes, View::Today, false, true));
        assert!(!should_stop_party_stream(View::Motes, View::Today, true, false));
        assert!(!should_stop_party_stream(View::Today, View::Motes, true, true));
        assert!(!should_stop_party_stream(View::Chat, View::Notes, true, true));
    }
}
