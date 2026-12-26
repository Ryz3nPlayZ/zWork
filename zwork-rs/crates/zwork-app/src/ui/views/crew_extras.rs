//! The rest of the Crew page: ready-made members, members as files, a member's
//! color and app limits, and joining another person's group chat by invite link.
//! Mirrors the React `components/crew` (crewTemplates, crewFile, CrewEditor,
//! JoinGroupDialog, and GroupThread's messages from other people).

use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};

use gpui_kit::component::input::InputEvent;

use super::crew::{answer_error, hex_color, initials, starts_run};
use super::week::GRID_MIN_WIDTH;
use super::*;
use crate::model::{Role, UiChat};
use crate::ui::crew_face::{COLORS, FACES, crew_face};

/// Who wrote a message that came from another person's computer: "room:Kim".
pub(crate) const ROOM_PREFIX: &str = "room:";
/// Files bigger than this aren't read: a crew member is a name and a page of instructions.
const FILE_MAX: usize = 64 * 1024;
const NAME_MAX: usize = 80;
const TOO_BIG: &str = "That file is too big to be a crew member.";
const NOT_A_MEMBER: &str = "That file isn't a saved crew member. Use a file made with \"Save as file\" in zWork.";

/// A ready-made crew member, plus when it works best.
struct Template {
    name: &'static str,
    avatar: &'static str,
    color: &'static str,
    when: &'static str,
    instructions: &'static str,
}

const TEMPLATES: [Template; 8] = [
    Template {
        name: "Chief of Staff",
        avatar: "star",
        color: "#3a6ea5",
        when: "Weekday mornings",
        instructions: "Each morning, look at my calendar for today and tomorrow and my email since yesterday.\n\
         Give me one short brief: meetings with anything I should prepare, clashes or double bookings, emails that need a reply today, and anything I promised someone that is now due.\n\
         Draft replies for the urgent emails but never send them; I'll check each one.",
    },
    Template {
        name: "Support Triage",
        avatar: "drop",
        color: "#2a9d8f",
        when: "A few times a day",
        instructions: "Read new customer messages in my support inbox.\n\
         Sort each one: urgent (something is broken or someone is upset), question, feature request, or spam.\n\
         For questions you can answer from earlier replies, draft an answer. List the urgent ones first with one line each.\n\
         Never send a reply, refund or promise without my yes.",
    },
    Template {
        name: "Bookkeeper",
        avatar: "square",
        color: "#52796f",
        when: "Mondays",
        instructions: "Every Monday, collect last week's receipts and invoices from my email and files.\n\
         Put each one in a spreadsheet row: date, who, what for, amount, currency, and whether it's paid.\n\
         Point out anything that looks like a duplicate, an unusual amount, or an invoice that is overdue. Don't pay or move money.",
    },
    Template {
        name: "Sales Follow-up",
        avatar: "flower",
        color: "#d97757",
        when: "Weekday afternoons",
        instructions: "Find conversations with possible customers where the last message was mine and nobody has answered in five days or more.\n\
         For each, draft a short, friendly follow-up that refers to what we last discussed. Keep it under 80 words.\n\
         Show me the drafts in a list; never send them without my yes.",
    },
    Template {
        name: "Recruiter",
        avatar: "cat",
        color: "#6d597a",
        when: "When a role is open",
        instructions: "When I give you a role, read the applications that come in for it.\n\
         For each applicant, write three lines: relevant experience, what stands out, and what to ask in an interview.\n\
         Rank them against what the role needs, and say why. Rank on the role's requirements only.\n\
         Don't contact applicants or reject anyone yourself.",
    },
    Template {
        name: "Researcher",
        avatar: "cloud",
        color: "#b5651d",
        when: "Whenever you ask",
        instructions: "Find reliable sources on the topic I give you: official sites, recent news, and well-known publications.\n\
         Compare what they say, point out where they disagree, and give me a short summary with a link for every fact.\n\
         Say clearly when something is uncertain or out of date.",
    },
    Template {
        name: "Website Coach",
        avatar: "hexagon",
        color: "#c9a227",
        when: "Once a week",
        instructions: "Once a week, look at my website the way someone arriving from a Google search would.\n\
         Find pages that load slowly, have a vague title, or don't say in the first lines who they're for.\n\
         Suggest the five changes most likely to bring more visitors, most useful first, with the exact new wording for each.\n\
         Don't change the website yourself; I'll decide what to use.",
    },
    Template {
        name: "Social Writer",
        avatar: "clover",
        color: "#a44a3f",
        when: "When you have news",
        instructions: "When I give you news, a finished project or a link, draft posts for my social accounts.\n\
         Read my earlier posts first and write the way I do. Fit each site's usual length.\n\
         Give me two versions of each post to pick from. Never post anything yourself.",
    },
];

/// What the editor starts from. Nothing is saved until the person presses Save.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Draft {
    pub name: String,
    pub avatar: String,
    pub color: String,
    pub instructions: String,
    pub apps: Vec<String>,
}

impl Draft {
    fn of_member(m: &Value) -> Draft {
        Draft {
            name: s(m, "name"),
            avatar: s(m, "avatar"),
            color: s(m, "color"),
            instructions: s(m, "instructions"),
            apps: m.get("apps").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// A member as a file (same format as the React app)
// ---------------------------------------------------------------------------

/// Settings up top, the job below.
fn to_file(m: &Draft) -> String {
    let line = |k: &str, v: &str| format!("{k}: {}\n", Value::from(v));
    format!(
        "---\n{}{}{}{}---\n\n{}\n",
        line("name", &m.name),
        line("avatar", &m.avatar),
        line("color", &m.color),
        line("apps", &m.apps.join(", ")),
        m.instructions.trim()
    )
}

/// "Chief of Staff" -> "chief-of-staff.md".
fn file_name(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.is_empty() { "crew-member.md".into() } else { format!("{}.md", words.join("-")) }
}

/// Reads a member file, treating it as untrusted: settings are plain text only, unknown
/// ones are skipped, and the picture and color must be ones zWork has.
fn from_file(bytes: &[u8]) -> Result<Draft, &'static str> {
    if bytes.len() > FILE_MAX {
        return Err(TOO_BIG);
    }
    let text = String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.split('\n');
    if lines.next().map(str::trim) != Some("---") {
        return Err(NOT_A_MEMBER);
    }
    let mut fields: HashMap<&str, String> = HashMap::new();
    loop {
        let raw = lines.next().ok_or(NOT_A_MEMBER)?;
        if raw.trim() == "---" {
            break;
        }
        let Some((key, value)) = raw.split_once(':').filter(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_lowercase())) else { continue };
        let value = value.trim();
        let value = if value.starts_with('"') { serde_json::from_str::<String>(value).map_err(|_| NOT_A_MEMBER)? } else { value.to_string() };
        fields.insert(key, value);
    }
    let field = |k: &str| fields.get(k).map_or("", |v| v.trim());
    let name: String = field("name").chars().take(NAME_MAX).collect();
    let instructions = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    if name.is_empty() || instructions.is_empty() {
        return Err(NOT_A_MEMBER);
    }
    let mut apps: Vec<String> = Vec::new();
    for a in field("apps").split(',').map(str::trim) {
        let ok = (1..=64).contains(&a.len()) && a.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
        if ok && !apps.iter().any(|x| x == a) {
            apps.push(a.to_string());
        }
    }
    Ok(Draft {
        name,
        avatar: FACES.iter().find(|a| **a == field("avatar")).unwrap_or(&FACES[0]).to_string(),
        color: COLORS.iter().find(|c| c.eq_ignore_ascii_case(field("color"))).unwrap_or(&COLORS[0]).to_string(),
        instructions,
        apps,
    })
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// The parts of the open editor that aren't text.
#[derive(Clone, Default)]
struct Look {
    /// Adding, not editing.
    new: bool,
    avatar: String,
    color: String,
    limit: bool,
    apps: BTreeSet<String>,
}

impl Look {
    /// The picked apps to save. A new member only gets apps zWork has; ones a file named but
    /// aren't here are left out.
    fn split_apps(&self, known: &[(String, String)]) -> (Vec<String>, Vec<String>) {
        self.apps.iter().cloned().partition(|a| !self.new || known.iter().any(|(id, _)| id == a))
    }
}

#[derive(Default)]
struct State {
    look: Look,
    /// Apps a member can be limited to: (id, name).
    apps: Vec<(String, String)>,
    /// The Join dialog, when open.
    join: Option<Join>,
    /// Something on the page (not in a form) didn't work.
    page_error: Option<String>,
}

#[derive(Clone, Default)]
struct Join {
    busy: bool,
    error: Option<String>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

thread_local! {
    static LINK_INPUT: RefCell<Option<Entity<InputState>>> = const { RefCell::new(None) };
}

pub(super) fn reset() {
    with(|s| {
        s.join = None;
        s.page_error = None;
    });
}

pub(super) fn joining() -> bool {
    with(|s| s.join.is_some())
}

/// The editor opens on `draft` (a member, a ready-made one, or a file).
pub(super) fn edit(new: bool, draft: &Draft) {
    with(|s| {
        s.join = None;
        s.page_error = None;
        s.look = Look {
            new,
            avatar: if draft.avatar.is_empty() { FACES[0].into() } else { draft.avatar.clone() },
            color: if draft.color.is_empty() { COLORS[0].into() } else { draft.color.clone() },
            limit: !draft.apps.is_empty(),
            apps: draft.apps.iter().map(|a| a.to_lowercase()).collect(),
        };
    });
}

/// "clover" -> "Clover".
pub(super) fn title(face: &str) -> String {
    let mut name = face.to_string();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    name
}

/// The open editor's face and colour, and whether its app limit has nothing picked.
pub(super) fn look_now() -> (String, String, bool) {
    with(|s| (s.look.avatar.clone(), s.look.color.clone(), s.look.limit && s.look.split_apps(&s.apps).0.is_empty()))
}

/// The next or previous face (the stage's arrows and Left/Right).
pub(super) fn cycle_look(delta: isize) {
    with(|s| {
        let at = FACES.iter().position(|f| *f == s.look.avatar).unwrap_or(0) as isize;
        s.look.avatar = FACES[(at + delta).rem_euclid(FACES.len() as isize) as usize].into();
    });
}

pub(super) fn draft_of(m: &Value) -> Draft {
    Draft::of_member(m)
}

/// Adds the color, picture and apps to what the editor saves, or says what's missing.
pub(super) fn finish(mut body: Value) -> Result<Value, String> {
    let (look, known) = with(|s| (s.look.clone(), s.apps.clone()));
    let (apps, _) = look.split_apps(&known);
    if look.limit && apps.is_empty() {
        return Err("Pick at least one app, or allow every connected app.".into());
    }
    body["avatar"] = look.avatar.into();
    body["color"] = look.color.into();
    body["apps"] = if look.limit { json!(apps) } else { json!([]) };
    Ok(body)
}

/// A chat with people on other computers in it.
pub(crate) fn is_shared(chat: &UiChat) -> bool {
    chat.server_id.as_deref().is_some_and(super::group::is_room)
}

/// A chat with crew or other people in it: messages go to the group, not to the assistant.
pub(crate) fn is_group(chat: &UiChat) -> bool {
    !chat.crew_ids.is_empty() || is_shared(chat)
}

/// Written on another person's computer.
pub(super) fn is_theirs(m: &crate::model::UiMessage) -> bool {
    from_room(m.speaker.as_deref()).is_some()
}

fn from_room(speaker: Option<&str>) -> Option<&str> {
    speaker?.strip_prefix(ROOM_PREFIX)
}

/// A crew member's face.
pub(super) fn face(member: &Value, size: f32) -> AnyElement {
    crew_face(&s(member, "avatar"), &s(member, "color"), size).into_any_element()
}

impl Root {
    pub(super) fn crew_extras_open(&mut self, cx: &mut Context<Self>) {
        reset();
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            if let Ok(v) = api.composio_apps().await {
                let apps = v.get("apps").and_then(Value::as_array).into_iter().flatten().map(|a| (s(a, "id").to_lowercase(), s(a, "name"))).collect();
                with(|s| s.apps = apps);
            }
            let _ = tx.send(()).await;
        });
        self.notify_when_done(rx, cx);
    }

    /// The file only fills the editor; nothing is saved until Save.
    fn crew_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        with(|s| s.page_error = None);
        let Some(path) = rfd::FileDialog::new().set_title("Add from file").add_filter("Crew member", &["md", "txt"]).pick_file() else { return };
        // Read no more than one byte past the limit, whatever was picked.
        let read = || -> std::io::Result<Vec<u8>> {
            use std::io::Read;
            let mut buf = Vec::new();
            std::fs::File::open(&path)?.take(FILE_MAX as u64 + 1).read_to_end(&mut buf)?;
            Ok(buf)
        };
        match read().map_err(|_| "Couldn't open that file.").and_then(|b| from_file(&b)) {
            Ok(draft) => self.crew_edit(None, Some(draft), window, cx),
            Err(e) => with(|s| s.page_error = Some(e.into())),
        }
        cx.notify();
    }

    pub(super) fn crew_to_file(&mut self, id: &str, cx: &mut Context<Self>) {
        with(|s| s.page_error = None);
        let Some(m) = self.crew_members.iter().find(|m| s(m, "id") == id).map(Draft::of_member) else { return };
        let Some(path) = rfd::FileDialog::new().set_title("Save as file").set_file_name(file_name(&m.name)).save_file() else { return };
        match std::fs::write(&path, to_file(&m)) {
            Ok(()) => self.toast(format!("{} saved as a file", m.name)),
            Err(_) => with(|s| s.page_error = Some("Couldn't save the file. Try again.".into())),
        }
        cx.notify();
    }

    fn join_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = LINK_INPUT.with(|i| {
            i.borrow_mut()
                .get_or_insert_with(|| {
                    let e = cx.new(|cx| InputState::new(window, cx).placeholder("https://tryzwork.app/join/…"));
                    cx.subscribe_in(&e, window, |this, _e, ev: &InputEvent, window, cx| match ev {
                        InputEvent::PressEnter { .. } => this.join_submit(window, cx),
                        _ => cx.notify(),
                    })
                    .detach();
                    e
                })
                .clone()
        });
        input.update(cx, |st, cx| {
            st.set_value("", window, cx);
            st.focus(window, cx);
        });
        with(|s| {
            s.join = Some(Join::default());
            s.page_error = None;
        });
        cx.notify();
    }

    /// The local backend joins through zWork's cloud and brings the messages here, then the chat opens.
    fn join_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = LINK_INPUT.with(|i| i.borrow().as_ref().map(|e| e.read(cx).value().trim().to_string())).unwrap_or_default();
        if link.is_empty() || with(|s| s.join.as_ref().is_none_or(|j| j.busy)) {
            return;
        }
        with(|s| s.join = Some(Join { busy: true, error: None }));
        cx.notify();
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded::<Result<String, String>>(1);
        runtime().spawn(async move {
            let r = match api.post("/api/rooms/join", json!({ "code": link })).await {
                Ok(v) => match (answer_error(&v), s(&v, "chat_id")) {
                    (None, id) if !id.is_empty() => Ok(id),
                    (e, _) => Err(e.unwrap_or_else(|| "zWork couldn't do that. Try again.".into())),
                },
                Err(e) => Err(api_error_text(&e)),
            };
            if r.is_ok() {
                super::group::load_rooms(&api).await;
            }
            let _ = tx.send(r).await;
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(r) = rx.recv().await else { return };
            let _ = this.update_in(cx, |root, window, cx| {
                match r {
                    Ok(id) => {
                        root.spawn_refresh_chats();
                        // Closed or gone elsewhere meanwhile: the chat is in the sidebar, so don't jump to it.
                        if with(|s| s.join.take().is_some()) && root.view == View::Crew {
                            root.open_chat(&id, window, cx);
                        }
                    }
                    Err(e) => with(|s| {
                        if let Some(j) = s.join.as_mut() {
                            *j = Join { busy: false, error: Some(e) };
                        }
                    }),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Other people write without us sending, so a shared chat is followed for as long as it's open.
    pub(crate) fn room_follow(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.active_chat_id.as_deref().map(|k| self.resolve_chat_key(k)) else { return };
        if self.chats.get(&key).is_some_and(|c| c.loaded && is_shared(c)) {
            self.group_watch(key, cx);
        }
    }

    /// A message another person (or their crew) wrote: on the left, under their name.
    pub(crate) fn render_room_message(&self, chat: &UiChat, idx: usize, prefix: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let msg = chat.messages.get(idx)?;
        let name = from_room(msg.speaker.as_deref())?;
        let prev = idx.checked_sub(1).and_then(|i| chat.messages.get(i)).and_then(|m| m.speaker.as_deref());
        let first = starts_run(prev, msg.speaker.as_deref());
        let text: AnyElement = if msg.role == Role::User {
            // As typed: only a crew's reply is formatted text.
            div().whitespace_normal().children(msg.text.trim().split('\n').map(|l| div().min_h(px(24.)).child(l.to_string()))).into_any_element()
        } else {
            crate::ui::markdown_view::render_markdown(&msg.text, &p, prefix, None, window, cx)
        };
        Some(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .w_full()
                .child(if first { widgets::person_avatar(&initials(name), 28., &p) } else { div().flex_none().w(px(28.)).into_any_element() })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(4.))
                        .flex_1()
                        .min_w(px(0.))
                        .when(first, |d| d.child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.ink_muted).child(name.to_string())))
                        .child(
                            div()
                                .max_w(px(560.))
                                .min_w(px(0.))
                                .px(px(16.))
                                .py(px(10.))
                                .rounded(px(20.))
                                .border_1()
                                .border_color(p.line)
                                .bg(p.paper_raised)
                                .text_size(px(15.))
                                .line_height(px(24.))
                                .text_color(p.ink)
                                .child(text),
                        ),
                )
                .into_any_element(),
        )
    }

    // -----------------------------------------------------------------------
    // Crew page
    // -----------------------------------------------------------------------

    pub(super) fn crew_extra_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette;
        vec![
            vbtn("crew_file", Some(IconName::FileUp), "Add from file", VBtn::Secondary, false, &p, cx, |this, window, cx| this.crew_from_file(window, cx)),
            vbtn("crew_join", Some(IconName::Link2), "Join a group", VBtn::Secondary, false, &p, cx, |this, window, cx| this.join_open(window, cx)),
        ]
    }

    pub(super) fn render_crew_error(&self) -> Option<AnyElement> {
        let e = with(|s| s.page_error.clone())?;
        Some(div().text_size(px(13.)).text_color(self.palette.error_text()).child(e).into_any_element())
    }

    pub(super) fn render_join(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let Join { busy, error } = with(|s| s.join.clone())?;
        let input = LINK_INPUT.with(|i| i.borrow().clone())?;
        let empty = input.read(cx).value().trim().is_empty();
        Some(
            widgets::card(&p)
                .child(section_heading(&p, "Join a group chat", None, Some("Paste the invite link someone sent you.")))
                .child(widgets::input_box(&p, &input))
                .when_some(error, |d, e| d.child(div().text_size(px(12.5)).text_color(p.error_text()).child(e)))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(widgets::button("crew_join_cancel", "Cancel", BtnKind::Ghost, &p, false, cx, |_this, _w, cx| {
                            with(|s| s.join = None);
                            cx.notify();
                        }))
                        .child(widgets::button(
                            "crew_join_go",
                            if busy { "Joining…" } else { "Join" },
                            BtnKind::Primary,
                            &p,
                            busy || empty,
                            cx,
                            |this, window, cx| this.join_submit(window, cx),
                        )),
                )
                .into_any_element(),
        )
    }

    /// The Look step: every face, then the colours (React's 6-column grid and swatches).
    pub(super) fn render_look_step(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let look = with(|s| s.look.clone());
        let mut grid = div().flex().flex_col().gap(px(6.)).w_full();
        for row in FACES.chunks(6) {
            let mut line = div().flex().gap(px(6.)).w_full();
            for &face in row {
                let on = look.avatar == face;
                let name = title(face);
                line = line.child(
                    div()
                        .id(SharedString::from(format!("crew_face_{face}")))
                        .role(gpui_kit::gpui::Role::RadioButton)
                        .aria_label(name.clone())
                        .aria_selected(on)
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .h(px(56.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(if on { p.ink.opacity(0.3) } else { crate::ui::motion::clear(p.ink) })
                        .when(on, |d| d.bg(p.overlay_selected))
                        .cursor_pointer()
                        .when(!on, |d| d.hover(move |s| s.bg(p.overlay_hover)))
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(name.clone()).build(window, cx))
                        .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                            with(|s| s.look.avatar = face.into());
                            cx.notify();
                        }))
                        .child(crew_face(face, &look.color, 30.)),
                );
            }
            grid = grid.child(line);
        }
        let mut colors = div().mt(px(20.)).flex().flex_wrap().gap(px(8.));
        for c in COLORS {
            let on = look.color.eq_ignore_ascii_case(c);
            colors = colors.child(
                div()
                    .id(SharedString::from(format!("crew_color_{c}")))
                    .role(gpui_kit::gpui::Role::RadioButton)
                    .aria_label(format!("Colour {c}"))
                    .aria_selected(on)
                    .size(px(32.))
                    .p(px(3.))
                    .rounded_full()
                    .border_2()
                    .border_color(if on { p.ink } else { crate::ui::motion::clear(p.ink) })
                    .cursor_pointer()
                    .when(!on, |d| d.hover(move |s| s.border_color(p.line_strong)))
                    .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                        with(|s| s.look.color = c.into());
                        cx.notify();
                    }))
                    .child(div().size_full().rounded_full().bg(hex_color(c).unwrap_or(p.line_strong))),
            );
        }
        div().mt(px(20.)).child(grid).child(colors).into_any_element()
    }

    /// The Apps step: every connected app, or only the ones picked (React's two radio cards and checklist).
    pub(super) fn render_apps_step(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (look, known) = with(|s| (s.look.clone(), s.apps.clone()));
        let mut col = div().mt(px(20.)).flex().flex_col().gap(px(8.));
        for (limit, label, body) in [(false, "Every connected app", "Including apps you connect later."), (true, "Only the apps I pick", "Everything else stays off for them.")] {
            let on = look.limit == limit;
            col = col.child(
                div()
                    .id(SharedString::from(format!("crew_limit_{limit}")))
                    .role(gpui_kit::gpui::Role::RadioButton)
                    .aria_label(label)
                    .aria_selected(on)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(16.))
                    .py(px(12.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if on { p.ink.opacity(0.4) } else { p.line })
                    .when(on, |d| d.bg(p.overlay_selected))
                    .cursor_pointer()
                    .when(!on, |d| d.hover(move |s| s.bg(p.overlay_hover)))
                    .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                        with(|s| s.look.limit = limit);
                        cx.notify();
                    }))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(label))
                    .child(div().text_size(px(12.5)).text_color(p.ink_muted).child(body)),
            );
        }
        if !look.limit {
            return col.into_any_element();
        }
        let (picked, left_out) = look.split_apps(&known);
        let mut list = div().mt(px(4.)).flex().flex_col().gap(px(4.));
        if !left_out.is_empty() {
            let text = format!("zWork doesn't have these apps, so they're left out: {}.", left_out.join(", "));
            list = list.child(div().mb(px(4.)).text_size(px(12.)).text_color(p.ink_muted).child(text));
        }
        // An app the member already has but this list doesn't know still shows, so it can be taken off.
        let extra: Vec<(String, String)> = look.apps.iter().filter(|a| !look.new && !known.iter().any(|(id, _)| id == *a)).map(|a| (a.clone(), a.clone())).collect();
        if known.is_empty() && extra.is_empty() {
            list = list.child(div().text_size(px(12.5)).text_color(p.ink_muted).child("No apps connected yet. Connect one in Connectors, then come back."));
        }
        for (id, name) in known.iter().cloned().chain(extra) {
            let on = look.apps.contains(&id);
            let check = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded(px(4.))
                .border_1()
                .border_color(if on { p.ink } else { p.line_strong })
                .when(on, |d| d.bg(p.ink).child(widgets::icon(IconName::Check, p.paper, 12.)));
            list = list.child(
                div()
                    .id(SharedString::from(format!("crew_app_{id}")))
                    .role(gpui_kit::gpui::Role::CheckBox)
                    .aria_label(name.clone())
                    .aria_selected(on)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(36.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(p.ink)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                        with(|s| {
                            if !s.look.apps.remove(&id) {
                                s.look.apps.insert(id.clone());
                            }
                        });
                        cx.notify();
                    }))
                    .child(check)
                    .child(name),
            );
        }
        if picked.is_empty() && !known.is_empty() {
            list = list.child(div().mt(px(4.)).text_size(px(12.)).text_color(p.error_text()).child("Pick at least one app, or allow every connected app."));
        }
        col.child(list).into_any_element()
    }

    /// Three cards to a row, two in a small window.
    pub(super) fn card_grid(&self, cards: Vec<AnyElement>, window: &Window) -> AnyElement {
        let per_row = if self.page_width(960., window) >= GRID_MIN_WIDTH { 3 } else { 2 };
        let mut grid = div().flex().flex_col().gap(px(12.)).w_full();
        let mut cards = cards.into_iter().peekable();
        while cards.peek().is_some() {
            let mut line = div().flex().gap(px(12.)).w_full();
            // An empty place in the last row keeps the same card width.
            for _ in 0..per_row {
                line = line.child(div().flex().flex_1().min_w(px(0.)).children(cards.next()));
            }
            grid = grid.child(line);
        }
        grid.into_any_element()
    }

    /// A crew member, yours or ready-made: face, name, job and a quiet last line.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn crew_card(
        &self,
        id: String,
        face: Div,
        name: &str,
        job: &str,
        foot: String,
        menu: Option<AnyElement>,
        cx: &mut Context<Self>,
        open: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    ) -> AnyElement {
        let p = self.palette;
        let (name, job) = (name.to_string(), job.replace('\n', " "));
        let card = hover_bg(id, p.paper_raised, p.paper_raised.blend(p.overlay_hover), cx, move |el, cx| {
            el.flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .p(px(16.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.line)
                .cursor_pointer()
                .active(|s| s.opacity(0.94))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| open(this, window, cx)))
                .child(face)
                .child(div().mt(px(12.)).truncate().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(name))
                .child(
                    div()
                        .flex_1()
                        .mt(px(4.))
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(p.ink_muted)
                        .child(job),
                )
                .child(div().mt(px(12.)).text_size(px(11.5)).text_color(p.ink_muted).child(foot))
        });
        div()
            .relative()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .child(card)
            .children(menu.map(|m| div().absolute().top(px(10.)).right(px(10.)).occlude().child(m)))
            .into_any_element()
    }

    /// Ready-made members not added yet (matched by name).
    pub(super) fn render_ready_made(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let taken: Vec<String> = self.crew_members.iter().map(|m| s(m, "name").trim().to_lowercase()).collect();
        let list: Vec<&'static Template> = TEMPLATES.iter().filter(|t| !taken.contains(&t.name.to_lowercase())).collect();
        if list.is_empty() {
            return None;
        }
        let cards = list
            .into_iter()
            .map(|t| {
                self.crew_card(
                    format!("crew_ready_{}", t.name),
                    crew_face(t.avatar, t.color, 48.),
                    t.name,
                    t.instructions,
                    format!("Works best: {}", t.when),
                    None,
                    cx,
                    move |this, window, cx| {
                        let draft = Draft {
                            name: t.name.into(),
                            avatar: t.avatar.into(),
                            color: t.color.into(),
                            instructions: t.instructions.into(),
                            apps: Vec::new(),
                        };
                        this.crew_edit(None, Some(draft), window, cx);
                    },
                )
            })
            .collect();
        let grid = self.card_grid(cards, window);
        let title = if self.crew_members.is_empty() { "Start with a ready-made member" } else { "Ready-made members" };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .mt(px(8.))
                .child(section_heading(&p, title, None, Some("Each one comes with a job already written. Change anything before you add them.")))
                .child(grid)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_stage_arrows_wrap_round_the_faces() {
        edit(true, &Draft { avatar: "clover".into(), ..Draft::default() });
        cycle_look(-1);
        assert_eq!(look_now().0, FACES[FACES.len() - 1]);
        cycle_look(2);
        assert_eq!(look_now().0, FACES[1]);
        assert_eq!(title("clover"), "Clover");
    }

    fn draft() -> Draft {
        Draft {
            name: "Chief \"C\" of Staff".into(),
            avatar: "star".into(),
            color: "#3a6ea5".into(),
            instructions: "Read my mail.\n---\nNever send.".into(),
            apps: vec!["gmail".into(), "one_drive".into()],
        }
    }

    #[test]
    fn a_member_survives_the_trip_through_a_file() {
        let file = to_file(&draft());
        assert_eq!(file.lines().nth(1), Some(r#"name: "Chief \"C\" of Staff""#));
        assert_eq!(from_file(file.as_bytes()), Ok(draft()));
        // Saved by a Windows editor: line ends and a byte order mark.
        let windows = format!("\u{feff}{}", file.replace('\n', "\r\n"));
        assert_eq!(from_file(windows.as_bytes()), Ok(draft()));
    }

    #[test]
    fn a_file_is_not_trusted() {
        let d = from_file(b"---\nname: Ana\nrun: rm -rf\nnot a setting\navatar: ../../x\ncolor: red\napps: gmail, gmail, bad app!, ,slack\n---\nDo things").unwrap();
        assert_eq!((d.avatar.as_str(), d.color.as_str()), ("clover", COLORS[0]));
        assert_eq!(d.apps, ["gmail", "slack"]);
        for bad in ["", "hello", "---\nname: Ana\nDo things", "---\nname: Ana\n---\n \n", "---\ncolor: x\n---\nDo things", "---\nname: \"Ana\n---\nDo things"] {
            assert_eq!(from_file(bad.as_bytes()), Err(NOT_A_MEMBER), "{bad:?}");
        }
        assert_eq!(from_file(&vec![b'a'; FILE_MAX + 1]), Err(TOO_BIG));
        let long = from_file(format!("---\nname: {}\n---\nJob", "é".repeat(200)).as_bytes()).unwrap();
        assert_eq!(long.name.chars().count(), NAME_MAX);
    }

    #[test]
    fn file_names_come_from_the_name() {
        assert_eq!(file_name("Chief of Staff"), "chief-of-staff.md");
        assert_eq!(file_name("  Zoë / Ops!"), "zoë-ops.md");
        assert_eq!(file_name("../.."), "crew-member.md");
    }

    #[test]
    fn ready_made_members_use_looks_the_app_has() {
        for t in &TEMPLATES {
            assert!(COLORS.contains(&t.color) && FACES.contains(&t.avatar) && !t.instructions.contains("  "), "{}", t.name);
        }
        assert!(COLORS.iter().all(|c| hex_color(c).is_some()));
    }

    #[test]
    fn a_new_member_only_gets_apps_zwork_has() {
        let known = [("gmail".to_string(), "Gmail".to_string())];
        let mut look = Look { new: true, apps: ["gmail".to_string(), "acme".to_string()].into(), ..Look::default() };
        assert_eq!(look.split_apps(&known), (vec!["gmail".into()], vec!["acme".into()]));
        look.new = false;
        assert_eq!(look.split_apps(&known).0.len(), 2);
    }

    #[test]
    fn a_chat_is_shared_until_you_leave_it() {
        let chat = |speaker: &str| UiChat::from_json(&json!({ "id": "c1", "messages": [{ "id": "1", "role": "user", "content": "hi", "speaker": speaker }] }));
        super::super::group::set_rooms(&json!({ "rooms": [{ "chat_id": "c1" }] }));
        assert!(is_shared(&chat("")) && is_group(&chat("")));
        // After leaving, other people's messages stay but nothing more is sent to them.
        super::super::group::set_rooms(&json!({ "rooms": [] }));
        assert!(!is_group(&chat("room:Kim")));
        assert_eq!(from_room(Some("room:Ada (Kim's crew)")), Some("Ada (Kim's crew)"));
        assert_eq!(from_room(Some("ada")), None);
    }
}
