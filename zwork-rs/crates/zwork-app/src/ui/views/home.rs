//! Home: somewhere to ask, what is next today, what needs you, and your widgets.

use super::*;
use crate::ui::page::{button, Kind};
use crate::app::SettingsTab;

// ---------------------------------------------------------------------------
// The day line: meetings, tasks that ran and tasks still to come, in order
// ---------------------------------------------------------------------------

/// A longer day folds away its earlier part.
const SHOW_ALL: usize = 8;
const TIME_W: f32 = 64.;
const RAIL_W: f32 = 24.;

#[derive(Clone, Debug, PartialEq)]
enum What {
    Meeting(Value),
    Ran(Value),
    /// A scheduled task still to run, by id.
    Due(String),
}

#[derive(Clone, Debug)]
struct Entry {
    what: What,
    title: String,
    at: i64,
    end: i64,
    all_day: bool,
}

impl Entry {
    fn past(&self, now: i64) -> bool {
        self.end <= now
    }
}

/// Everything of today in order. `midnight` is where today ends.
fn day_entries(today: &Value, tasks: &[Value], now: i64, midnight: i64) -> Vec<Entry> {
    let mut out = Vec::new();
    for m in today.get("meetings").and_then(Value::as_array).into_iter().flatten() {
        let title = pick_str(m, &["title"]).unwrap_or_else(|| "Meeting".into());
        let what = What::Meeting(m.clone());
        if m.get("all_day").and_then(Value::as_bool).unwrap_or(false) {
            out.push(Entry { what, title, at: i64::MIN, end: midnight, all_day: true });
        } else if let Some(at) = parse_meeting_dt(&s(m, "start")).map(|d| d.timestamp_millis()) {
            let end = parse_meeting_dt(&s(m, "end")).map_or(at + 30 * 60_000, |d| d.timestamp_millis());
            out.push(Entry { what, title, at, end, all_day: false });
        }
    }
    for r in today.pointer("/overnight/runs").and_then(Value::as_array).into_iter().flatten() {
        let at = r.get("ran_at").and_then(Value::as_i64).unwrap_or(0);
        let title = pick_str(r, &["title"]).unwrap_or_else(|| "Scheduled task".into());
        out.push(Entry { what: What::Ran(r.clone()), title, at, end: at, all_day: false });
    }
    for t in tasks.iter().filter(|t| week::on_the_clock(t)) {
        let Some(next) = t.get("next_run_at").and_then(Value::as_i64).filter(|n| *n < midnight) else { continue };
        // A task whose time just came is starting now.
        let at = next.max(now + 1);
        out.push(Entry { what: What::Due(s(t, "id")), title: s(t, "title"), at, end: at + 1, all_day: false });
    }
    out.sort_by_key(|e| e.at);
    out
}

/// The meeting that is on, or else the next one.
fn focal(entries: &[Entry], now: i64) -> Option<usize> {
    let meeting = |e: &Entry| matches!(e.what, What::Meeting(_)) && !e.all_day;
    entries
        .iter()
        .position(|e| meeting(e) && e.at <= now && now < e.end)
        .or_else(|| entries.iter().position(|e| meeting(e) && e.at > now))
}

/// How many entries at the start fold away: a long day keeps the last two past ones.
fn folded(entries: &[Entry], now: i64) -> usize {
    if entries.len() <= SHOW_ALL {
        return 0;
    }
    entries.iter().filter(|e| e.past(now)).count().saturating_sub(2)
}

/// "in 3 h 20 min"
fn in_words(ms: i64) -> String {
    let mins = (ms + 59_999) / 60_000;
    match (mins / 60, mins % 60) {
        (0, m) => format!("in {} min", m.max(1)),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

/// "With Noor, Emil and Ida. Studio, second floor"
fn people(m: &Value) -> String {
    let names: Vec<String> = m
        .get("attendees")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let name = pick_str(a, &["name", "email"])?;
            let first = name.split(['@', ' ']).next().unwrap_or(&name);
            Some(first.to_string())
        })
        .collect();
    let who = match names.as_slice() {
        [] => "Just you".to_string(),
        [a] => format!("With {a}"),
        [a, b] => format!("With {a} and {b}"),
        [a, b, c] => format!("With {a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("With {a}, {b} and {} others", rest.len()),
    };
    match s(m, "location").trim() {
        "" => who,
        link if link.starts_with("http") => format!("{who}. Online"),
        place => format!("{who}. {place}"),
    }
}

/// "Good morning, Robin", or without the name when there is none.
fn greeting(hour: u32, name: &str) -> String {
    let hello = match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    };
    if name.is_empty() { hello.into() } else { format!("{hello}, {name}") }
}

/// Messages zWork can't go on without: a step to approve, or a question.
fn waits_for_you(item: &Value) -> bool {
    item.get("done_at").is_none_or(Value::is_null) && (inbox::asks_ok(item) || s(item, "kind") == "question")
}

/// One quiet line inside a Home tile when that section has nothing to show.
fn today_empty_line(p: &Palette, text: &str) -> Div {
    div()
        .px(px(14.))
        .pt(px(10.))
        .pb(px(14.))
        .text_size(px(12.5))
        .line_height(px(19.))
        .text_color(p.ink_soft)
        .child(text.to_string())
}

/// One stop on the day line: time, marker on the line, and what it is.
struct Stop {
    time: String,
    /// How far down the time and the marker sit, to line up with the title.
    drop: f32,
    marker: Div,
    ink: Rgba,
    bold: bool,
    first: bool,
    last: bool,
}

impl Stop {
    fn draw(self, p: &Palette, body: impl IntoElement) -> AnyElement {
        let dot = self.drop + 10.;
        div()
            .flex()
            .w_full()
            .child(
                div()
                    .flex_none()
                    .w(px(TIME_W))
                    .pt(px(self.drop))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_weight(if self.bold { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(self.ink)
                    .whitespace_nowrap()
                    .child(self.time),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(RAIL_W))
                    .child(
                        div()
                            .absolute()
                            .left(px(RAIL_W / 2. - 0.5))
                            .w(px(1.))
                            .top(px(if self.first { dot } else { 0. }))
                            .map(|d| if self.last { d.h(px(if self.first { 0. } else { dot })) } else { d.bottom_0() })
                            .bg(p.line_strong),
                    )
                    .child(div().absolute().top(px(dot - 4.5)).left_0().right_0().flex().justify_center().child(self.marker)),
            )
            .child(div().flex_1().min_w(px(0.)).pl(px(8.)).pb(px(if self.last { 0. } else { 20. })).child(body))
            .into_any_element()
    }
}

fn dot(p: &Palette) -> Div {
    div().size(px(9.)).rounded_full().bg(p.paper)
}

fn two_lines(p: &Palette, title: String, ink: Rgba, second: AnyElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.))
        .child(page::cut_title(title, FontWeight::MEDIUM, ink))
        .child(div().flex().w_full().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_soft).child(second))
}

fn plain(text: impl Into<SharedString>) -> AnyElement {
    div().w_full().truncate().child(text.into()).into_any_element()
}

impl Root {
    fn go(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        clear_hover_state();
        self.open_view(view, window, cx);
    }

    /// Opens the Inbox with this message open.
    fn open_in_inbox(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.go(View::Inbox, window, cx);
        if !id.is_empty() {
            ui_set_expanded(&format!("inbox_{id}"), true);
        }
    }

    pub(crate) fn send_home_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.home_ask_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return self.home_ask_input.update(cx, |i, cx| i.focus(window, cx));
        }
        // The question stays in the box until a chat has it (`home_ask_arrived`).
        if !self.ask_now(&text, window, cx) {
            self.open_view(View::Today, window, cx);
        }
    }

    fn prep_button(&self, m: &Value, key: usize, kind: Kind, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let busy = Root::today_prep_busy(&s(m, "id"));
        let meeting = m.clone();
        button(format!("today_prep_{key}"), if busy { "Preparing…" } else { "Prep me for this" }, kind)
            .small()
            .disabled(busy)
            .on(&self.palette, window, cx, move |this, _, cx| this.today_prep(&meeting, cx))
    }

    /// The meeting that matters now: the only card on the line.
    fn focal_card(&self, e: &Entry, m: &Value, key: usize, can_prep: bool, now: i64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let when = if e.at <= now { format!("on now, until {}", time_of_ms(e.end)) } else { in_words(e.at - now) };
        div()
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .px(px(14.))
            .pt(px(11.))
            .pb(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .child(div().flex_1().min_w(px(0.)).child(page::cut_title(e.title.clone(), FontWeight::SEMIBOLD, p.ink)))
                    .child(page::row_note(&p, when)),
            )
            .child(div().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_soft).child(plain(people(m))))
            .when(can_prep, |d| d.child(div().mt(px(12.)).flex().child(self.prep_button(m, key, Kind::Primary, window, cx))))
            .into_any_element()
    }

    /// A task that ran: opens in place to show what it found.
    fn ran_row(&self, e: &Entry, r: &Value, early: i64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(r, "task_id");
        let key = format!("run_{id}");
        let open = ui_expanded(&key);
        let (word, color) = match s(r, "status").as_str() {
            "failed" => ("Didn't finish.", p.error_text()),
            "needs_you" => ("Needs your OK.", p.warning_text()),
            _ if e.at < early => ("Finished overnight.", p.ink_soft),
            _ => ("Finished.", p.ink_soft),
        };
        let headline = s(r, "headline");
        let headline = headline.trim_start_matches(inbox::OK_PREFIX).to_string();
        let second = div()
            .flex()
            .w_full()
            .gap(px(4.))
            .child(div().flex_none().text_color(color).child(word))
            .when(!headline.is_empty() && headline != e.title, |d| d.child(div().flex_1().min_w(px(0.)).truncate().child(headline)));
        let item = r.pointer("/item_ids/0").and_then(Value::as_str).unwrap_or_default().to_string();
        let summary = s(r, "summary").replace("**", "");
        let head = page::open_line(key.clone(), e.title.clone(), Some(open), two_lines(&p, e.title.clone(), p.ink_soft, second.into_any_element()), &p, window, cx, move |_, _, cx| {
            ui_toggle(&key);
            cx.notify();
        });
        div()
            .w_full()
            .child(head)
            .when(open, |d| {
                d.child(
                    div()
                        .pt(px(8.))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(12.))
                        .when(!summary.is_empty(), |d| {
                            d.child(div().w_full().max_w(px(620.)).text_size(px(13.)).line_height(px(20.)).text_color(p.ink_soft).child(summary))
                        })
                        .child(button(format!("run_inbox_{id}"), "Open in Inbox", Kind::Secondary).small().on(&p, window, cx, move |this, w, cx| {
                            this.open_in_inbox(&item, w, cx)
                        })),
                )
            })
            .into_any_element()
    }

    fn due_row(&self, e: &Entry, id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let task = self.schedules.get("tasks").and_then(Value::as_array).and_then(|a| a.iter().find(|t| s(t, "id") == id));
        let how = task.map(scheduled::how_often).unwrap_or_default();
        let how = how.strip_prefix("Every").map_or(how.clone(), |rest| format!("every{rest}"));
        let second = if how.is_empty() { "Scheduled task".into() } else { format!("Scheduled task, {how}") };
        let id = id.to_string();
        page::open_line(format!("due_{id}"), e.title.clone(), None, two_lines(&p, e.title.clone(), p.ink, plain(second)), &p, window, cx, move |this, w, cx| {
            this.go(View::Scheduled, w, cx);
            this.show_task(&id, true);
        })
    }

    fn day_line(&self, entries: &[Entry], now: i64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mail = MAIL_VISIBLE && self.today.pointer("/mail/connected").and_then(Value::as_bool).unwrap_or(false);
        let early = parse_meeting_dt(&chrono::Local::now().format("%Y-%m-%dT08:00:00").to_string()).map_or(0, |d| d.timestamp_millis());
        let focus = focal(entries, now);
        let hide = if ui_expanded("today_earlier") { 0 } else { folded(entries, now) };
        let now_at = entries.iter().position(|e| !e.all_day && e.at > now).unwrap_or(entries.len());
        let nothing_left = entries.iter().all(|e| e.past(now));
        let mut stops: Vec<(Stop, AnyElement)> = Vec::new();
        let stop = |time: String, marker: Div, ink: Rgba, bold: bool| Stop { time, drop: 0., marker, ink, bold, first: false, last: false };
        let mut left = hide;
        for i in 0..=entries.len() {
            if i == now_at {
                let line = div().relative().w_full().h(px(20.)).child(div().absolute().top(px(9.5)).left(px(-20.)).right_0().h(px(1.)).bg(p.ink));
                let marker = div().size(px(9.)).flex().items_center().justify_center().child(div().size(px(7.)).rounded_full().bg(p.ink));
                stops.push((stop(time_of_ms(now), marker, p.ink, true), line.into_any_element()));
            }
            let Some(e) = entries.get(i) else { break };
            let past = e.past(now);
            if past && left > 0 {
                left -= 1;
                continue;
            }
            let time = if e.all_day { "All day".into() } else { time_of_ms(e.at) };
            let ink = if past { p.ink_soft } else { p.ink };
            let ring = dot(&p).border_1().border_color(p.ink_muted);
            // A done event's dot is faint, so it reads lighter than the ring of what is still ahead.
            let marker = if past { dot(&p).bg(p.ink_faint) } else { ring };
            let (at, body) = match &e.what {
                What::Meeting(m) => {
                    let has_past = m.get("past_notes").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
                    let can_prep = !past && (mail || has_past);
                    if focus == Some(i) {
                        let marker = dot(&p).border_2().border_color(p.ink);
                        (Stop { drop: 12., ..stop(time, marker, p.ink, true) }, self.focal_card(e, m, i, can_prep, now, window, cx))
                    } else {
                        let on = !e.all_day && e.at <= now && !past;
                        let second = if on { format!("On now, until {}. {}", time_of_ms(e.end), people(m)) } else { people(m) };
                        let row = div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .child(two_lines(&p, e.title.clone(), ink, plain(second)))
                            .when(can_prep, |d| d.child(self.prep_button(m, i, Kind::Quiet, window, cx)));
                        (stop(time, marker, ink, false), row.into_any_element())
                    }
                }
                What::Ran(r) => (stop(time, marker, ink, false), self.ran_row(e, r, early, window, cx)),
                What::Due(id) => (stop(time, marker, ink, false), self.due_row(e, id, window, cx)),
            };
            stops.push((at, body));
        }
        let total = stops.len();
        div()
            .flex()
            .flex_col()
            .w_full()
            .when(hide > 0, |d| {
                d.child(div().flex().ml(px(-10.)).mb(px(8.)).child(button("today_earlier", "Show earlier", Kind::Quiet).small().on(&p, window, cx, |_, _, cx| {
                    ui_set_expanded("today_earlier", true);
                    cx.notify();
                })))
            })
            .children(stops.into_iter().enumerate().map(|(i, (at, body))| Stop { first: i == 0, last: i + 1 == total, ..at }.draw(&p, body)))
            .when(nothing_left, |d| {
                d.child(div().pl(px(TIME_W + RAIL_W + 8.)).pt(px(8.)).text_size(px(13.)).line_height(px(20.)).text_color(p.ink_soft).child("Nothing else today."))
            })
            .into_any_element()
    }

    fn home_day(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let open = button("today_open_sched", "Open Scheduled", Kind::Quiet).small().on(&p, window, cx, |this, w, cx| this.go(View::Scheduled, w, cx));
        let open = div().mr(px(-10.)).my(px(-4.)).child(open).into_any_element();
        let calendar = self.today.pointer("/calendar/state").and_then(Value::as_str).unwrap_or_default();
        let body = if self.today.is_null() && self.today_failed {
            page::error_note("today_retry", "zWork couldn't load your day. Nothing is lost.", &p, window, cx, |this, _, cx| this.reload_home(false, cx))
        } else if self.today.is_null() || !self.schedules_loaded {
            page::loading_row("today_loading", "Looking at your day…", &p)
        } else {
            let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
            let now = chrono::Local::now();
            let midnight = week::midnight_ms(&chrono::Local, now.date_naive().succ_opt().unwrap_or(now.date_naive()));
            let entries = day_entries(&self.today, &tasks, now.timestamp_millis(), midnight);
            let day = if entries.is_empty() {
                let schedule = button("today_schedule", "Schedule a task", Kind::Secondary).on(&p, window, cx, |this, w, cx| {
                    this.go(View::Scheduled, w, cx);
                    this.open_schedule_form(None, w, cx);
                });
                let connect = (calendar == "not_connected").then(|| {
                    button("today_connect", "Connect a calendar", Kind::Quiet).on(&p, window, cx, |this, w, cx| {
                        this.go(View::Settings, w, cx);
                        this.open_settings_tab(SettingsTab::Connectors, cx);
                    })
                });
                let buttons = div().flex().flex_wrap().justify_center().gap(px(8.)).child(schedule).children(connect);
                let why = "Meetings from your calendar and tasks you schedule show up here.";
                page::empty_state(&p, "Nothing planned today", why, Some(buttons.into_any_element()))
            } else {
                self.day_line(&entries, now.timestamp_millis(), window, cx)
            };
            let failed = (calendar == "error").then(|| {
                let text = "zWork couldn't read your calendar. Scheduled tasks are still shown.";
                page::error_note("today_calendar_retry", text, &p, window, cx, |this, _, cx| this.reload_home(true, cx))
            });
            div().flex().flex_col().gap(px(16.)).w_full().children(failed).child(day).into_any_element()
        };
        page::section(&p, "Today", None, Some(open), div().w_full().pt(px(4.)).child(body)).into_any_element()
    }

    /// Steps to approve and questions, first three; None when nothing waits.
    fn home_waiting(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let items = self.inbox.get("items").and_then(Value::as_array)?;
        let waiting: Vec<&Value> = items.iter().filter(|i| waits_for_you(i)).collect();
        if waiting.is_empty() {
            return None;
        }
        let mut rows = Vec::new();
        for item in waiting.iter().take(3) {
            let id = s(item, "id");
            let title = if inbox::asks_ok(item) { inbox::step_plain(item).0 } else { s(item, "title") };
            let open = id.clone();
            let review = button(format!("waiting_{id}"), "Review", Kind::Secondary).small();
            let review = review.on(&p, window, cx, move |this, w, cx| this.open_in_inbox(&open, w, cx));
            rows.push(page::list_row(format!("waiting_row_{id}"), title).second(self.inbox_source(item)).trailing(review));
        }
        let more = waiting.len().saturating_sub(3);
        let label = if more > 0 { format!("Open Inbox, {more} more") } else { "Open Inbox".into() };
        let open = button("today_open_inbox", label, Kind::Quiet).small().on(&p, window, cx, |this, w, cx| this.go(View::Inbox, w, cx));
        let open = div().mr(px(-10.)).my(px(-4.)).child(open).into_any_element();
        let list = page::list_group(rows, &p, window, cx);
        Some(page::section(&p, "Waiting for you", Some(waiting.len()), Some(open), list).into_any_element())
    }

    /// Loads Home again; `calendar` also asks the calendar anew instead of using the last answer.
    fn reload_home(&mut self, calendar: bool, cx: &mut Context<Self>) {
        self.today_failed = false;
        if calendar {
            let (api, tx) = (self.api.clone(), self.tx.clone());
            runtime().spawn(async move {
                let r = api.get("/api/today?refresh=1").await.map_err(|e| api_error_text(&e));
                let _ = tx.send(AppEvent::TodayLoaded(r)).await;
            });
        } else {
            self.spawn_load_view(View::Today, cx);
        }
        cx.notify();
    }

    pub(crate) fn render_today(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let name = pick_str(&self.today, &["name"]).or_else(|| self.user.as_ref().and_then(|u| pick_str(u, &["name"]))).unwrap_or_default();
        let now = chrono::Local::now();
        let hour = now.format("%H").to_string().parse().unwrap_or(9);

        let input = self.home_ask_input.clone();
        let ask = page::ask_box("home_ask", &input, "Ask zWork anything", &p, window, cx, |this, w, cx| this.send_home_ask(w, cx));
        let mut prompts = div().flex().flex_wrap().gap(px(8.)).w_full();
        for (label, prompt) in [
            ("Plan my day", "Plan my day around my meetings and tasks."),
            ("Catch me up", "Catch me up on what happened while I was away."),
            ("Check my inbox", "What is waiting for me in my inbox?"),
        ] {
            prompts = prompts.child(button(format!("home_{label}"), label, Kind::Secondary).small().on(&p, window, cx, move |this, w, cx| {
                clear_hover_state();
                this.ask_in_new_chat(prompt, w, cx);
            }));
        }

        let day = self.home_day(window, cx);
        let waiting = self.home_waiting(window, cx);
        let columns = match (waiting, self.is_narrow(window)) {
            (None, _) => day,
            (Some(w), true) => div().flex().flex_col().gap(px(32.)).w_full().child(w).child(day).into_any_element(),
            (Some(w), false) => div()
                .flex()
                .items_start()
                .gap(px(32.))
                .w_full()
                .child(div().flex_1().min_w(px(0.)).child(day))
                .child(div().flex_none().w(px(312.)).child(w))
                .into_any_element(),
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(32.))
            .w_full()
            .child(div().flex().flex_col().gap(px(10.)).w_full().child(ask).child(prompts))
            .child(columns)
            .children(self.home_mail(window, cx))
            .children(self.render_today_widgets(window, cx));

        let add = button("today_add_home", "Add to Home", Kind::Secondary).icon(IconName::Plus).on(&p, window, cx, |this, w, cx| {
            clear_hover_state();
            this.ask_in_new_chat("Make a widget for my Home page: ", w, cx);
        });
        let refresh = page::icon_button("today_refresh", IconName::RefreshCw, "Refresh", &p, window, cx, |this, _, cx| this.reload_home(false, cx));
        page::page_shell("today_scroll", greeting(hour, name.trim()), now.format("%A, %B %-d").to_string())
            .action(refresh)
            .action(add)
            .body(self, content, window, cx)
    }

    /// Mail that waits on an answer; shows only while Mail is on and Gmail is connected.
    fn home_mail(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !(MAIL_VISIBLE && self.today.pointer("/mail/connected").and_then(Value::as_bool).unwrap_or(false)) {
            return None;
        }
        let p = self.palette;
        let waiting = self.today.get("waiting").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut rows: Vec<AnyElement> = Vec::new();
        let can_send = self.today.get("can_send").and_then(Value::as_bool).unwrap_or(false);
        let total = waiting.len();
        for (i, w) in waiting.iter().enumerate() {
            let thread_id = s(w, "thread_id");
            let from_name = pick_str(w, &["from_name"]).unwrap_or_default();
            let from_addr = pick_str(w, &["from_addr"]).unwrap_or_default();
            let who = if from_name.is_empty() { from_addr.clone() } else { from_name.clone() };
            let subject = pick_str(w, &["subject"]).unwrap_or_else(|| "(no subject)".into());
            let snippet = pick_str(w, &["snippet"]).unwrap_or_default();
            let reason = pick_str(w, &["reason"]).unwrap_or_default();
            let date_ms = w.get("date_ms").and_then(Value::as_i64).unwrap_or(0);
            let has_draft = w.get("draft").map(|d| !d.is_null()).unwrap_or(false);
            let exp_key = format!("waiting_{thread_id}");
            let expanded = ui_expanded(&exp_key);
            let exp_key_click = exp_key.clone();
            let exp_key_open = exp_key.clone();
            let is_last = i + 1 == total;
            let reply = expanded.then(|| self.draft_reply(&thread_id, w.get("draft"), &from_addr, can_send, window, cx));
            let row = hover_bg(
                format!("today_waiting_{thread_id}"),
                p.paper_raised,
                p.paper_raised.blend(p.overlay_hover),
                cx,
                move |el, cx| {
                    let mut el = el
                        .flex()
                        .flex_col()
                        .w_full()
                        .when(!is_last, |d| d.border_b_1().border_color(p.line_soft));
                    let head = div()
                        .id(SharedString::from(format!("today_waiting_head_{exp_key_click}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .w_full()
                        .px(px(14.))
                        .py(px(10.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                            ui_toggle(&exp_key_click);
                            cx.notify();
                        }))
                        .child(icon_tile(
                            &p,
                            if reason.to_lowercase().contains("asked") {
                                IconName::MessageCircleQuestionMark
                            } else {
                                IconName::MessageSquare
                            },
                            if reason.to_lowercase().contains("asked") { Tone::Info } else { Tone::Neutral },
                            false,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(1.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.))
                                        .w_full()
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.ink)
                                                .child(who.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.))
                                                .text_size(px(13.))
                                                .text_color(p.ink_soft)
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(format!("· {subject}")),
                                        ),
                                )
                                .when(!expanded, |d| {
                                    let mut line = reason.clone();
                                    if has_draft {
                                        line.push_str(" · Reply drafted");
                                    }
                                    if !snippet.is_empty() {
                                        if !line.is_empty() {
                                            line.push_str(" · ");
                                        }
                                        line.push_str(&snippet);
                                    }
                                    if line.is_empty() {
                                        d
                                    } else {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(p.ink_soft)
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(line),
                                        )
                                    }
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .flex_none()
                                .when(has_draft && !expanded, |d| d.child(badge(&p, "Reply drafted", Tone::Success)))
                                .child(div().text_size(px(11.5)).text_color(p.ink_faint).child(rel_time(date_ms)))
                                .child(widgets::icon(
                                    if expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                                    p.ink_faint,
                                    14.,
                                )),
                        );
                    el = el.child(head);
                    if expanded {
                        let mut body = div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .pl(px(58.))
                            .pr(px(14.))
                            .pb(px(14.));
                        if !snippet.is_empty() {
                            body = body.child(
                                div()
                                    .max_w(px(680.))
                                    .text_size(px(12.5))
                                    .line_height(px(19.))
                                    .text_color(p.ink_soft)
                                    .whitespace_normal()
                                    .child(format!("“{snippet}”")),
                            );
                        }
                        if !reason.is_empty() || has_draft {
                            let line = match (reason.is_empty(), has_draft) {
                                (false, true) => format!("{reason} · Reply drafted"),
                                (false, false) => reason.clone(),
                                (true, true) => "Reply drafted".to_string(),
                                (true, false) => String::new(),
                            };
                            body = body.child(div().text_size(px(11.5)).text_color(p.ink_muted).child(line));
                        }
                        body = body.children(reply);
                        let dismiss_id = thread_id.clone();
                        body = body.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.))
                                .child(vbtn(
                                    format!("waiting_open_inbox_{thread_id}"),
                                    None,
                                    "Open in Inbox",
                                    VBtn::Secondary,
                                    false,
                                    &p,
                                    cx,
                                    |this, window, cx| {
                                        clear_hover_state();
                                        this.open_view(View::Inbox, window, cx);
                                    },
                                ))
                                .child(vbtn(
                                    format!("waiting_dismiss_{thread_id}"),
                                    Some(IconName::X),
                                    "Doesn't need me",
                                    VBtn::Ghost,
                                    false,
                                    &p,
                                    cx,
                                    move |this, _w, cx| {
                                        clear_hover_state();
                                        this.waiting_dismiss(dismiss_id.clone(), cx);
                                    },
                                )),
                        );
                        el = el.child(fade_in(body, format!("waiting_exp_{exp_key_open}"), 180, 4.0));
                    }
                    el
                },
            );
            rows.push(row);
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .w_full()
                .pt(px(8.))
                .child(section_heading(
                    &p,
                    "Waiting on you",
                    (!waiting.is_empty()).then_some(waiting.len()),
                    Some("People whose messages look like they need an answer from you."),
                ))
                .child(if rows.is_empty() {
                    let synced = self.today.pointer("/mail/messages").and_then(Value::as_u64).unwrap_or(0) > 0;
                    today_empty_line(
                        &p,
                        if synced { "Nothing in your inbox is waiting on an answer." } else { "Your mail is still syncing to this computer." },
                    )
                    .pb(px(14.))
                    .into_any_element()
                } else {
                    self.today_list_card(rows)
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .text_size(px(12.5))
                        .text_color(p.ink_soft)
                        .child("Draft replies to new mail that waits on me (up to 5 a day)")
                        .child(widgets::toggle(
                            "today_auto_draft",
                            self.today.get("auto_draft").and_then(Value::as_bool).unwrap_or(false),
                            &p,
                            cx,
                            |this, on, _w, cx| this.today_set_auto_draft(on, cx),
                        )),
                )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn at(t: &str) -> i64 {
        parse_meeting_dt(&format!("2026-12-22T{t}:00")).map_or(0, |d| d.timestamp_millis())
    }

    fn midnight() -> i64 {
        parse_meeting_dt("2026-12-23T00:00:00").map_or(0, |d| d.timestamp_millis())
    }

    fn meeting(title: &str, a: &str, b: &str) -> Value {
        json!({ "title": title, "start": format!("2026-12-22T{a}:00"), "end": format!("2026-12-22T{b}:00") })
    }

    fn titles(e: &[Entry]) -> Vec<&str> {
        e.iter().map(|e| e.title.as_str()).collect()
    }

    #[test]
    fn a_day_mixes_what_ran_meetings_and_what_is_due() {
        let today = json!({
            "meetings": [{ "title": "Holiday", "all_day": true, "start": "2026-12-22" }, meeting("Review", "14:00", "15:00"), meeting("Budget", "09:00", "09:30")],
            "overnight": { "runs": [{ "task_id": "n", "title": "News", "ran_at": at("06:00") }] },
        });
        let tasks = [
            json!({ "id": "a", "title": "Invoices", "next_run_at": at("17:00") }),
            json!({ "id": "b", "title": "Tomorrow", "next_run_at": midnight() + 1 }),
            json!({ "id": "c", "title": "Paused", "next_run_at": at("18:00"), "enabled": false }),
        ];
        let now = at("10:40");
        let day = day_entries(&today, &tasks, now, midnight());
        assert_eq!(titles(&day), ["Holiday", "News", "Budget", "Review", "Invoices"]);
        assert_eq!(focal(&day, now), Some(3));
        assert_eq!(focal(&day, at("14:30")), Some(3), "the one that is on");
        assert_eq!(focal(&day, at("16:00")), None);
        // The all-day one stays ahead until midnight.
        assert_eq!(day.iter().filter(|e| e.past(now)).count(), 2);
    }

    #[test]
    fn a_full_day_folds_its_start() {
        let list: Vec<Value> = (0..10).map(|i| meeting("m", &format!("{:02}:00", 8 + i), &format!("{:02}:30", 8 + i))).collect();
        let day = day_entries(&json!({ "meetings": list }), &[], 0, midnight());
        assert_eq!(folded(&day, at("13:45")), 4);
        assert_eq!(folded(&day, at("07:00")), 0);
        assert_eq!(folded(&day[..8], at("16:00")), 0);
    }

    #[test]
    fn says_when_and_with_whom() {
        assert_eq!(in_words(200 * 60_000), "in 3 h 20 min");
        assert_eq!(in_words(120 * 60_000), "in 2 h");
        assert_eq!(in_words(1_000), "in 1 min");
        let with = |n: &[&str], place: &str| people(&json!({ "attendees": n.iter().map(|e| json!({ "email": e, "name": "" })).collect::<Vec<_>>(), "location": place }));
        assert_eq!(with(&[], ""), "Just you");
        assert_eq!(with(&["noor@x.eu", "emil@x.eu"], "Studio"), "With noor and emil. Studio");
        assert_eq!(with(&["a@x", "b@x", "c@x", "d@x"], "https://meet.example/x"), "With a, b and 2 others. Online");
        assert_eq!(greeting(9, "Robin"), "Good morning, Robin");
        assert_eq!(greeting(2, ""), "Good evening");
    }

    #[test]
    fn only_open_requests_and_questions_wait_for_you() {
        assert!(waits_for_you(&json!({ "pending_action": {}, "done_at": null })));
        assert!(waits_for_you(&json!({ "kind": "question" })));
        assert!(!waits_for_you(&json!({ "kind": "question", "done_at": 5 })));
        assert!(!waits_for_you(&json!({ "kind": "result" })));
    }
}
