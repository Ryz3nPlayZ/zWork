//! The week calendar on Scheduled. Mirrors the React
//! `components/scheduled/week.ts` (what goes on which day) and `WeekView.tsx`.
//!
//! Read-only: when each scheduled task runs, plus the events saved in zWork
//! and Google's. Two things at the same time sit one above the
//! other, so nothing is ever covered.

use std::sync::{LazyLock, Mutex};

use chrono::{Datelike, Days, Local, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use gpui_kit::component::tooltip::Tooltip;

use super::*;

/// Interval jobs more often than this show once per day ("Every 2 hours") instead of one entry per run.
const SPREAD_BELOW_MIN: i64 = 360;
/// Below this width the 7 columns get too thin to read, so the week turns into a list of days.
pub(super) const GRID_MIN_WIDTH: f32 = 720.;
const REFRESH: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------
// What goes on which day (unit tested; any time zone, so clock changes can be too)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// One run of a task.
    Run(Value),
    /// A task that runs many times a day.
    Repeat(Value),
    Meeting,
}

#[derive(Clone, Debug)]
struct Item {
    kind: Kind,
    title: String,
    /// Epoch ms; None = all day.
    at: Option<i64>,
    past: bool,
}

/// Monday of the week holding `d`.
fn start_of_week(d: NaiveDate) -> NaiveDate {
    d.week(chrono::Weekday::Mon).first_day()
}

fn add_days(d: NaiveDate, n: i64) -> NaiveDate {
    d.checked_add_signed(chrono::Duration::days(n)).unwrap_or(d)
}

/// The moment the clock on the wall reads `t`. In the hour a clock change skips, the time
/// moves on by that hour; in the hour it repeats, the first one counts (as in the React app).
fn wall_ms<Z: TimeZone>(tz: &Z, t: NaiveDateTime) -> i64 {
    match tz.from_local_datetime(&t) {
        LocalResult::Single(d) | LocalResult::Ambiguous(d, _) => d.timestamp_millis(),
        LocalResult::None => t
            .checked_sub_days(Days::new(1))
            .and_then(|y| tz.from_local_datetime(&y).earliest())
            .map_or_else(|| t.and_utc().timestamp_millis(), |y| y.timestamp_millis() + 86_400_000),
    }
}

pub(super) fn midnight_ms<Z: TimeZone>(tz: &Z, day: NaiveDate) -> i64 {
    wall_ms(tz, day.and_time(NaiveTime::MIN))
}

/// A field like "09:30" on `day`.
fn field_ms<Z: TimeZone>(tz: &Z, day: NaiveDate, v: &Value, key: &str) -> Option<i64> {
    let t = NaiveTime::parse_from_str(v.get(key)?.as_str()?, "%H:%M").ok()?;
    Some(wall_ms(tz, day.and_time(t)))
}

/// Every run of the turned-on clock jobs, and every event, in the 7 days from `week`, one
/// sorted list per day. Email jobs have no time, so they are left out.
fn week_items<Z: TimeZone>(tz: &Z, tasks: &[Value], events: &[Value], week: NaiveDate, now: i64) -> Vec<Vec<Item>> {
    let days: Vec<NaiveDate> = (0..7).map(|i| add_days(week, i)).collect();
    // The start of each day, and of the day after the last.
    let starts: Vec<i64> = (0..8).map(|i| midnight_ms(tz, add_days(week, i))).collect();
    let mut out: Vec<Vec<Item>> = vec![Vec::new(); 7];

    for t in tasks.iter().filter(|t| on_the_clock(t)) {
        let created = t.get("created_at").and_then(Value::as_i64).unwrap_or(0);
        let title = s(t, "title");
        let run = |ms: i64| Item { kind: Kind::Run(t.clone()), title: title.clone(), at: Some(ms), past: ms < now };
        if let Some(every) = t.get("interval_minutes").and_then(Value::as_i64).filter(|m| *m > 0) {
            if every < SPREAD_BELOW_MIN {
                for i in (0..7).filter(|i| starts[i + 1] > created) {
                    out[i].push(Item { kind: Kind::Repeat(t.clone()), title: title.clone(), at: None, past: starts[i + 1] <= now });
                }
                continue;
            }
            // Runs are a fixed time apart, so they are counted from the next one, back or forward.
            let step = every * 60_000;
            let anchor = t.get("next_run_at").and_then(Value::as_i64).unwrap_or(created);
            let mut ms = starts[0] + (anchor - starts[0]).rem_euclid(step);
            while ms < starts[7] {
                if ms >= created {
                    if let Some(day) = (0..7).find(|i| ms < starts[i + 1]) {
                        out[day].push(run(ms));
                    }
                }
                ms += step;
            }
        } else {
            let on: Vec<u64> = t.get("daily_weekdays").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect();
            for (i, day) in days.iter().enumerate() {
                // Backend weekday numbers: 0 = Sunday.
                if !on.is_empty() && !on.contains(&u64::from(day.weekday().num_days_from_sunday())) {
                    continue;
                }
                if let Some(ms) = field_ms(tz, *day, t, "daily_time").filter(|ms| *ms >= created - 60_000) {
                    out[i].push(run(ms));
                }
            }
        }
    }

    for e in events {
        let date = s(e, "date");
        let Some(i) = days.iter().position(|d| d.to_string() == date) else { continue };
        let at = field_ms(tz, days[i], e, "start_time");
        let end = match (at, field_ms(tz, days[i], e, "end_time")) {
            // It ends after midnight: that is a time on the next day.
            (Some(a), Some(b)) if b < a => field_ms(tz, add_days(days[i], 1), e, "end_time").unwrap_or(b),
            (Some(_), Some(b)) => b,
            (Some(a), None) => a,
            (None, _) => starts[i + 1],
        };
        out[i].push(Item { kind: Kind::Meeting, title: s(e, "title"), at, past: end <= now });
    }

    // Whole-day things first, then by time.
    for list in &mut out {
        list.sort_by_key(|x| x.at.unwrap_or(-1));
    }
    out
}

pub(super) fn enabled(t: &Value) -> bool {
    t.get("enabled").and_then(Value::as_bool).unwrap_or(true)
}

pub(super) fn by_email(t: &Value) -> bool {
    s(t, "trigger_type") == "email"
}

pub(super) fn on_the_clock(t: &Value) -> bool {
    enabled(t) && !by_email(t)
}

/// Google's meetings around this week, in the shape saved events have.
fn google_events(today: &Value) -> Vec<Value> {
    let list = today.get("week_meetings").or_else(|| today.get("meetings")).and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter(|m| s(m, "source") == "google")
        .filter_map(|m| {
            let start = s(m, "start");
            if m.get("all_day").and_then(Value::as_bool).unwrap_or(false) {
                return Some(json!({ "title": s(m, "title"), "date": start.get(..10)? }));
            }
            let at = parse_meeting_dt(&start)?;
            let end = parse_meeting_dt(&s(m, "end")).map(|e| e.format("%H:%M").to_string());
            Some(json!({
                "title": s(m, "title"),
                "date": at.date_naive().to_string(),
                "start_time": at.format("%H:%M").to_string(),
                "end_time": end,
            }))
        })
        .collect()
}

/// "Dec 21 – 27, 2026", "Nov 30 – Dec 6, 2026", "Dec 28, 2026 – Jan 3, 2027".
fn range_label(a: NaiveDate) -> String {
    let b = add_days(a, 6);
    let end = if a.month() == b.month() { b.format("%-d, %Y") } else { b.format("%b %-d, %Y") };
    let start = if a.year() == b.year() { a.format("%b %-d") } else { a.format("%b %-d, %Y") };
    format!("{start} – {end}")
}

/// What the calendar leaves out, in words.
fn notes(tasks: &[Value]) -> Vec<String> {
    let email = tasks.iter().filter(|t| enabled(t) && by_email(t)).count();
    let paused = tasks.iter().filter(|t| !enabled(t)).count();
    let mut out = Vec::new();
    match email {
        0 => {}
        1 => out.push("1 task runs when an email arrives, so it isn't on the calendar.".into()),
        n => out.push(format!("{n} tasks run when an email arrives, so they aren't on the calendar.")),
    }
    match paused {
        0 => {}
        1 => out.push("1 paused task isn't shown.".into()),
        n => out.push(format!("{n} paused tasks aren't shown.")),
    }
    out
}

/// The message box's text once `prompt` is added: what was typed stays, and nothing goes in twice.
fn with_prompt(typed: &str, prompt: &str) -> String {
    let kept = typed.trim_end();
    if kept.is_empty() {
        prompt.to_string()
    } else if kept.ends_with(prompt.trim_end()) {
        typed.to_string()
    } else {
        format!("{kept}\n\n{prompt}")
    }
}

/// The chat request behind "Plan my week": what's still to come this week, in plain lines.
fn plan_prompt(days: &[Vec<Item>], week: NaiveDate) -> String {
    let mut lines = Vec::new();
    for (i, items) in days.iter().enumerate() {
        let day = add_days(week, i as i64).format("%a, %b %-d");
        for x in items.iter().filter(|x| !x.past) {
            let time = match (&x.kind, x.at) {
                (Kind::Repeat(_), _) => "repeats".into(),
                (_, Some(ms)) => time_of_ms(ms),
                _ => "all day".into(),
            };
            lines.push(format!("- {day}, {time}: {}", x.title));
        }
    }
    if lines.is_empty() {
        return "Help me plan my week. Nothing is on my calendar yet. What I need to get done: ".into();
    }
    format!(
        "Help me plan the rest of my week. This is already on my calendar:\n{}\n\nWhere do I have room, and what should I put there? What I need to get done: ",
        lines.join("\n")
    )
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Default)]
struct State {
    /// Events saved in zWork; None until the first answer.
    events: Option<Vec<Value>>,
    failed: bool,
    /// Weeks away from this one, on Scheduled and on Home.
    offset: i64,
    home_offset: i64,
    polling: bool,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

const VIEW_KEY: &str = "sched.week";

/// Whether Scheduled shows the week rather than the list.
pub(super) fn week_shown() -> bool {
    ui_expanded(VIEW_KEY)
}

/// A page opens on this week, and Scheduled on its list.
pub(crate) fn week_reset() {
    with(|s| (s.offset, s.home_offset) = (0, 0));
    ui_set_expanded(VIEW_KEY, false);
}

impl Root {
    /// Opens a new chat with `prompt` ready to send, after anything typed and not sent yet.
    pub(crate) fn ask_in_new_chat(&mut self, prompt: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.new_chat(cx);
        let draft = with_prompt(&self.typed(cx), prompt);
        self.composer.update(cx, |state, cx| state.set_value(draft, window, cx));
        self.open_view(View::Chat, window, cx);
    }

    fn week_fetch(&self, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        runtime().spawn(async move {
            let got = api.get("/api/events").await;
            with(|s| {
                s.failed = got.is_err();
                if let Ok(v) = got {
                    s.events = Some(v.get("events").and_then(Value::as_array).cloned().unwrap_or_default());
                }
            });
            let _ = tx.send(()).await;
        });
        self.notify_when_done(rx, cx);
    }

    /// Loads the events, and keeps them, the tasks and "Now" current until Home or Scheduled is left.
    pub(crate) fn week_open(&mut self, cx: &mut Context<Self>) {
        self.week_fetch(cx);
        // Google's meetings come with Home's data.
        self.today_fetch();
        if with(|s| std::mem::replace(&mut s.polling, true)) {
            return;
        }
        cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| loop {
            cx.background_executor().timer(REFRESH).await;
            let alive = this
                .update(cx, |root, cx| {
                    let open = matches!(root.view, View::Today | View::Scheduled);
                    if open {
                        root.week_fetch(cx);
                        root.today_fetch();
                        // Quietly: being offline for a minute isn't worth a message each time.
                        let (api, tx) = (root.api.clone(), root.tx.clone());
                        runtime().spawn(async move {
                            if let Ok(v) = api.list_schedules().await {
                                let _ = tx.send(AppEvent::SchedulesLoaded(Ok(v))).await;
                            }
                        });
                    }
                    open
                })
                .unwrap_or(false);
            if !alive {
                with(|s| s.polling = false);
                return;
            }
        })
        .detach();
    }

    /// Room for a page's content: the window without the sidebar, the pane's edges and the page's padding.
    pub(super) fn page_width(&self, page_max: f32, window: &Window) -> f32 {
        let sidebar = if self.sidebar_open { 248. } else { 0. };
        (window.viewport_size().width.as_f32() - sidebar - 10.).min(page_max) - 48.
    }

    /// List | Week, above the Scheduled page.
    pub(super) fn week_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        segmented("sched_view", &[(false, "List", None), (true, "Week", None)], &week_shown(), &self.palette, cx, |_this, v, _w, cx| {
            ui_set_expanded(VIEW_KEY, v);
            cx.notify();
        })
    }

    /// Meetings and jobs on each day of the week `offset` weeks from this one, for Home's week at a glance.
    pub(super) fn week_counts(&self, offset: i64) -> Vec<(usize, usize)> {
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut events = with(|s| s.events.clone()).unwrap_or_default();
        events.extend(google_events(&self.today));
        let now = Local::now();
        let week = add_days(start_of_week(now.date_naive()), 7 * offset);
        week_items(&Local, &tasks, &events, week, now.timestamp_millis())
            .iter()
            .map(|day| {
                let meetings = day.iter().filter(|x| x.kind == Kind::Meeting).count();
                (meetings, day.len() - meetings)
            })
            .collect()
    }

    /// The week calendar. `embedded` is the width it has inside a Home block: there it
    /// has a "Plan my week" button and no empty page of its own.
    pub(super) fn render_week(&self, embedded: Option<f32>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let home = embedded.is_some();
        let (saved, failed, offset) = with(|s| (s.events.clone(), s.failed, if home { s.home_offset } else { s.offset }));
        if !(self.schedules_loaded && (saved.is_some() || failed)) {
            return page::loading_row("week_loading", "Loading your week…", &p);
        }
        let mut events = saved.unwrap_or_default();
        events.extend(google_events(&self.today));
        if embedded.is_none() && !failed && events.is_empty() && !tasks.iter().any(on_the_clock) {
            let chat = page::button("week_empty_chat", "Start a chat", page::Kind::Secondary).on(&p, window, cx, |this, window, cx| {
                this.new_chat(cx);
                this.open_view(View::Chat, window, cx);
            });
            let how = "Ask zWork in a chat, like “every Monday at 9, list my unpaid invoices”, or press New task. It shows up here on the days it runs.";
            return page::empty_state(&p, "Nothing on your calendar yet", how, Some(chat));
        }

        let now = Local::now();
        let today = now.date_naive();
        let week = add_days(start_of_week(today), 7 * offset);
        let days = week_items(&Local, &tasks, &events, week, now.timestamp_millis());
        let mut notes = notes(&tasks);
        if embedded.is_some() && days.iter().all(Vec::is_empty) {
            notes.push(if offset == 0 { "Nothing planned this week yet." } else { "Nothing planned that week yet." }.into());
        }

        let move_to = |to: Option<i64>| {
            move |_this: &mut Root, _w: &mut Window, cx: &mut Context<Root>| {
                with(|s| {
                    let at = if home { &mut s.home_offset } else { &mut s.offset };
                    *at = to.map_or(0, |d| *at + d);
                });
                cx.notify();
            }
        };
        let mut buttons = div().flex().flex_wrap().items_center().gap(px(6.));
        if embedded.is_some() {
            let this_week = start_of_week(today);
            let prompt = plan_prompt(&week_items(&Local, &tasks, &events, this_week, now.timestamp_millis()), this_week);
            buttons = buttons.child(page::button("week_plan", "Plan my week", page::Kind::Secondary).icon(IconName::CalendarRange).on(&p, window, cx, move |this, window, cx| {
                this.ask_in_new_chat(&prompt, window, cx);
            }));
        }
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(range_label(week)))
            .child(
                buttons
                    .child(page::button("week_today", "Today", page::Kind::Secondary).disabled(offset == 0).on(&p, window, cx, move_to(None)))
                    .child(page::outline_icon_button("week_prev", IconName::ChevronLeft, "Previous week", &p, window, cx, move_to(Some(-1))))
                    .child(page::outline_icon_button("week_next", IconName::ChevronRight, "Next week", &p, window, cx, move_to(Some(1)))),
            );

        let wide = embedded.unwrap_or_else(|| self.page_width(page::PAGE_W + 48., window)) >= GRID_MIN_WIDTH;
        let (radius, edge, tall) = if embedded.is_some() { (12., p.line_soft, 132.) } else { (16., p.line, 220.) };
        let mut grid = div().flex().w_full().rounded(px(radius)).border_1().border_color(edge).bg(p.paper).overflow_hidden().when(!wide, |d| d.flex_col());
        for (i, items) in days.iter().enumerate() {
            let day = add_days(week, i as i64);
            let is_today = day == today;
            // Where today stands between what already ran and what is still to come.
            let upcoming = is_today.then(|| items.iter().position(|x| !x.past).unwrap_or(items.len()));
            let mut list = div().flex().flex_col().flex_1().w_full().min_w(px(0.)).gap(px(2.));
            if items.is_empty() && !wide {
                list = list.child(div().px(px(8.)).py(px(4.)).text_size(px(12.)).text_color(p.ink_soft).child("Nothing scheduled"));
            }
            for (j, item) in items.iter().enumerate() {
                if upcoming == Some(j) {
                    list = list.child(now_line(&p));
                }
                list = list.child(self.week_item(item, format!("{day}_{j}"), cx));
            }
            if upcoming == Some(items.len()) && !items.is_empty() {
                list = list.child(now_line(&p));
            }
            let col = div()
                .flex()
                .min_w(px(0.))
                .border_color(p.line_soft)
                .when(is_today, |d| d.bg(p.paper_raised))
                .child(day_label(&p, day, is_today, wide))
                .child(list);
            grid = grid.child(if wide {
                col.flex_col().flex_1().px(px(6.)).pt(px(10.)).pb(px(8.)).gap(px(8.)).min_h(px(tall)).when(i > 0, |d| d.border_l_1())
            } else {
                col.w_full().gap(px(12.)).px(px(12.)).py(px(10.)).when(i > 0, |d| d.border_t_1())
            });
        }

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(toolbar)
            .child(grid)
            .when(failed, |d| {
                d.child(div().text_size(px(12.)).text_color(p.error_text()).child("Couldn't load your calendar events. zWork tries again in a minute."))
            })
            .when(!notes.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(p.ink_soft).child(notes.join(" "))))
            .into_any_element()
    }

    /// Meetings blue, jobs terracotta. A task opens for editing.
    fn week_item(&self, item: &Item, key: String, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let time = match (&item.kind, item.at) {
            (Kind::Repeat(t), _) => schedule_summary(t),
            (_, Some(ms)) => time_of_ms(ms),
            _ => "All day".into(),
        };
        let meeting = item.kind == Kind::Meeting;
        let color = if meeting { p.chart_1 } else { p.chart_2 };
        let tip = item.title.clone();
        let el = div()
            .id(SharedString::from(format!("week_{key}")))
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .gap(px(2.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(8.))
            .border_l_2()
            .border_color(color)
            .bg(color.opacity(0.10))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(11.5))
                    .text_color(p.ink_soft)
                    .when(meeting, |d| d.child(widgets::icon(IconName::Users, p.ink_soft, 12.)))
                    .child(div().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child(time)),
            )
            .child(
                div()
                    .w_full()
                    .text_size(px(12.5))
                    .line_height(px(17.))
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_color(if item.past { p.ink_soft } else { p.ink })
                    .child(item.title.clone()),
            );
        let (Kind::Run(task) | Kind::Repeat(task)) = &item.kind else { return el.into_any_element() };
        let task = task.clone();
        el.cursor_pointer()
            .hover(move |s| s.bg(color.opacity(0.16)))
            .active(|s| s.opacity(0.94))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                this.open_schedule_form(Some(&task), window, cx);
            }))
            .into_any_element()
    }
}

fn day_label(p: &Palette, day: NaiveDate, is_today: bool, wide: bool) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .when(wide, |d| d.px(px(6.)))
        .when(!wide, |d| d.w(px(76.)).self_start().pt(px(2.)))
        .child(div().font_weight(FontWeight::MEDIUM).text_color(if is_today { p.ink } else { p.ink_muted }).child(day.format("%a").to_string()))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(22.))
                .min_w(px(22.))
                .px(px(4.))
                .rounded_full()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if is_today { p.paper } else { p.ink })
                .when(is_today, |d| d.bg(p.ink))
                .child(day.day().to_string()),
        )
}

fn now_line(p: &Palette) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .py(px(4.))
        .child(div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child("Now"))
        .child(div().flex_1().h(px(1.)).bg(p.ink))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use core::prelude::v1::test;

    /// UTC-5 with an hour's summer time from 8 March to 1 November 2026, like New York.
    #[derive(Clone, Copy)]
    struct NewYork;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn dt(m: u32, day: u32, h: u32, min: u32) -> NaiveDateTime {
        d(m, day).and_hms_opt(h, min, 0).unwrap()
    }

    fn hours(h: i32) -> FixedOffset {
        FixedOffset::east_opt(h * 3600).unwrap()
    }

    impl TimeZone for NewYork {
        type Offset = FixedOffset;
        fn from_offset(_: &FixedOffset) -> Self {
            NewYork
        }
        fn offset_from_local_date(&self, day: &NaiveDate) -> LocalResult<FixedOffset> {
            self.offset_from_local_datetime(&day.and_time(NaiveTime::MIN))
        }
        fn offset_from_local_datetime(&self, t: &NaiveDateTime) -> LocalResult<FixedOffset> {
            let summer = *t >= dt(3, 8, 3, 0) && *t < dt(11, 1, 2, 0);
            let winter = *t < dt(3, 8, 2, 0) || *t >= dt(11, 1, 1, 0);
            match (summer, winter) {
                (true, true) => LocalResult::Ambiguous(hours(-4), hours(-5)),
                (true, false) => LocalResult::Single(hours(-4)),
                (false, true) => LocalResult::Single(hours(-5)),
                (false, false) => LocalResult::None,
            }
        }
        fn offset_from_utc_date(&self, day: &NaiveDate) -> FixedOffset {
            self.offset_from_utc_datetime(&day.and_time(NaiveTime::MIN))
        }
        fn offset_from_utc_datetime(&self, t: &NaiveDateTime) -> FixedOffset {
            hours(if *t >= dt(3, 8, 7, 0) && *t < dt(11, 1, 6, 0) { -4 } else { -5 })
        }
    }

    fn ms(m: u32, day: u32, h: u32, min: u32) -> i64 {
        wall_ms(&NewYork, dt(m, day, h, min))
    }

    /// Wednesday 16 Dec 2026, noon.
    fn noon() -> i64 {
        ms(12, 16, 12, 0)
    }

    fn items(tasks: Value, events: Value, week: NaiveDate, now: i64) -> Vec<Vec<Item>> {
        week_items(&NewYork, tasks.as_array().unwrap(), events.as_array().unwrap(), week, now)
    }

    fn counts(days: &[Vec<Item>]) -> Vec<usize> {
        days.iter().map(Vec::len).collect()
    }

    /// The wall clock at each item, "Wed 18:00".
    fn clocks(days: &[Vec<Item>]) -> Vec<String> {
        days.iter()
            .flatten()
            .filter_map(|x| x.at)
            .map(|at| NewYork.timestamp_millis_opt(at).unwrap().naive_local().format("%a %H:%M").to_string())
            .collect()
    }

    #[test]
    fn a_week_starts_on_monday() {
        assert_eq!(start_of_week(d(12, 16)), d(12, 14));
        assert_eq!(start_of_week(d(12, 14)), d(12, 14));
        assert_eq!(start_of_week(d(12, 20)), d(12, 14)); // Sunday belongs to the week before
        assert_eq!(start_of_week(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()), d(12, 28));
    }

    #[test]
    fn a_weekday_job_shows_monday_to_friday() {
        let days = items(json!([{ "daily_time": "09:00", "daily_weekdays": [1, 2, 3, 4, 5] }]), json!([]), d(12, 14), noon());
        assert_eq!(counts(&days), [1, 1, 1, 1, 1, 0, 0]);
        assert_eq!(days.iter().flatten().map(|x| x.past).collect::<Vec<_>>(), [true, true, true, false, false]);
        let sunday = items(json!([{ "daily_time": "09:00", "daily_weekdays": [0] }]), json!([]), d(12, 14), noon());
        assert_eq!(counts(&sunday), [0, 0, 0, 0, 0, 0, 1]);
        let every = items(json!([{ "daily_time": "09:00", "daily_weekdays": null }]), json!([]), d(12, 14), noon());
        assert_eq!(counts(&every), [1; 7]);
    }

    #[test]
    fn leaves_out_runs_before_the_job_existed_and_paused_and_email_jobs() {
        let days = items(
            json!([
                { "daily_time": "09:00", "created_at": ms(12, 16, 10, 0) },
                { "daily_time": "09:00", "enabled": false },
                { "trigger_type": "email" },
                { "daily_time": "soon" },
            ]),
            json!([]),
            d(12, 14),
            noon(),
        );
        assert_eq!(counts(&days), [0, 0, 0, 1, 1, 1, 1]);
    }

    #[test]
    fn frequent_jobs_show_once_a_day_and_slow_ones_at_each_run() {
        let often = items(json!([{ "interval_minutes": 120, "created_at": ms(12, 15, 10, 0) }]), json!([]), d(12, 14), noon());
        assert_eq!(counts(&often), [0, 1, 1, 1, 1, 1, 1]);
        assert!(often.iter().flatten().all(|x| matches!(x.kind, Kind::Repeat(_)) && x.at.is_none()));
        assert!(often[1][0].past && !often[2][0].past);
        let slow = items(json!([{ "interval_minutes": 2880, "next_run_at": ms(12, 16, 18, 0) }]), json!([]), d(12, 14), noon());
        assert_eq!(clocks(&slow), ["Mon 18:00", "Wed 18:00", "Fri 18:00", "Sun 18:00"]);
        // Weeks after and before the next run count from it too.
        let later = items(json!([{ "interval_minutes": 2880, "next_run_at": ms(12, 16, 18, 0) }]), json!([]), d(12, 21), noon());
        assert_eq!(clocks(&later), ["Tue 18:00", "Thu 18:00", "Sat 18:00"]);
        let before = items(json!([{ "interval_minutes": 2880, "next_run_at": ms(12, 16, 18, 0) }]), json!([]), d(12, 7), noon());
        assert_eq!(clocks(&before), ["Tue 18:00", "Thu 18:00", "Sat 18:00"]);
    }

    #[test]
    fn a_run_at_midnight_belongs_to_the_day_it_starts() {
        let days = items(json!([{ "interval_minutes": 1440, "next_run_at": ms(12, 16, 0, 0) }]), json!([]), d(12, 14), noon());
        assert_eq!(counts(&days), [1; 7]);
        assert_eq!(clocks(&days)[0], "Mon 00:00");
    }

    #[test]
    fn events_sit_on_their_date_all_day_ones_first() {
        let days = items(
            json!([{ "title": "Job", "daily_time": "08:00", "daily_weekdays": [4] }]),
            json!([
                { "title": "Dentist", "date": "2026-12-17", "start_time": "10:00", "end_time": "10:30" },
                { "title": "Holiday", "date": "2026-12-17", "start_time": null, "end_time": null },
                { "title": "Clash", "date": "2026-12-17", "start_time": "10:00", "end_time": "11:00" },
                { "title": "Next week", "date": "2026-12-21" },
            ]),
            d(12, 14),
            noon(),
        );
        assert_eq!(days[3].iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["Holiday", "Job", "Dentist", "Clash"]);
        assert_eq!(days.iter().flatten().count(), 4);
    }

    #[test]
    fn an_event_past_midnight_is_on_until_the_next_day() {
        let party = json!([{ "title": "Party", "date": "2026-12-15", "start_time": "22:00", "end_time": "01:30" }]);
        let at = |now| {
            let days = items(json!([]), party.clone(), d(12, 14), now);
            assert_eq!(counts(&days), [0, 1, 0, 0, 0, 0, 0]);
            days[1][0].past
        };
        assert!(!at(ms(12, 15, 21, 0)));
        assert!(!at(ms(12, 16, 1, 0)));
        assert!(at(ms(12, 16, 1, 30)));
        // An all-day event lasts until midnight.
        let all_day = json!([{ "title": "Fair", "date": "2026-12-15" }]);
        assert!(!items(json!([]), all_day.clone(), d(12, 14), ms(12, 15, 23, 59))[1][0].past);
        assert!(items(json!([]), all_day, d(12, 14), ms(12, 16, 0, 0))[1][0].past);
    }

    #[test]
    fn clock_changes_keep_daily_jobs_at_their_time() {
        let nine = json!([{ "daily_time": "09:00" }]);
        // Summer time starts on Sunday 8 March and ends on Sunday 1 November.
        for (week, sunday_hours) in [(d(3, 2), 23), (d(10, 26), 25)] {
            let days = items(nine.clone(), json!([]), week, 0);
            assert_eq!(clocks(&days), ["Mon 09:00", "Tue 09:00", "Wed 09:00", "Thu 09:00", "Fri 09:00", "Sat 09:00", "Sun 09:00"]);
            assert_eq!(midnight_ms(&NewYork, add_days(week, 7)) - midnight_ms(&NewYork, add_days(week, 6)), sunday_hours * 3_600_000);
        }
        // 02:30 doesn't exist that Sunday, so it runs an hour on; 01:30 comes twice, and the first counts.
        assert_eq!(clocks(&items(json!([{ "daily_time": "02:30" }]), json!([]), d(3, 2), 0))[6], "Sun 03:30");
        assert_eq!(ms(11, 1, 1, 30), dt(11, 1, 5, 30).and_utc().timestamp_millis());
    }

    #[test]
    fn clock_changes_shift_jobs_that_run_a_fixed_time_apart() {
        let daily = json!([{ "interval_minutes": 1440, "next_run_at": ms(3, 7, 23, 30) }]);
        // 24 hours after Saturday 23:30 is Monday 00:30, so that Sunday has no run.
        assert_eq!(counts(&items(daily.clone(), json!([]), d(3, 2), 0)), [1, 1, 1, 1, 1, 1, 0]);
        assert_eq!(clocks(&items(daily, json!([]), d(3, 9), 0))[0], "Mon 00:30");
    }

    #[test]
    fn dates_read_in_words() {
        assert_eq!(range_label(d(12, 14)), "Dec 14 – 20, 2026");
        assert_eq!(range_label(d(11, 30)), "Nov 30 – Dec 6, 2026");
        assert_eq!(range_label(d(12, 28)), "Dec 28, 2026 – Jan 3, 2027");
    }

    #[test]
    fn google_meetings_keep_their_local_date() {
        let start = Local.with_ymd_and_hms(2026, 12, 15, 23, 0, 0).unwrap();
        let today = json!({ "week_meetings": [
            { "title": "Late call", "source": "google", "start": start.to_rfc3339(), "end": (start + chrono::Duration::hours(2)).to_rfc3339() },
            { "title": "Holiday", "source": "google", "all_day": true, "start": "2026-12-17", "end": "2026-12-18" },
            { "title": "Already saved here", "source": "zwork", "start": start.to_rfc3339() },
        ]});
        assert_eq!(
            google_events(&today),
            [
                json!({ "title": "Late call", "date": "2026-12-15", "start_time": "23:00", "end_time": "01:00" }),
                json!({ "title": "Holiday", "date": "2026-12-17" }),
            ]
        );
        assert!(google_events(&json!(null)).is_empty());
    }

    #[test]
    fn says_what_the_calendar_leaves_out() {
        let t = json!([{ "enabled": false }, { "trigger_type": "email" }, { "trigger_type": "email", "enabled": false }, {}]);
        assert_eq!(notes(t.as_array().unwrap()), ["1 task runs when an email arrives, so it isn't on the calendar.", "2 paused tasks aren't shown."]);
        assert!(notes(&[]).is_empty());
    }

    #[test]
    fn a_ready_request_keeps_what_was_typed() {
        assert_eq!(with_prompt("  \n", "Plan: "), "Plan: ");
        assert_eq!(with_prompt("Dear Sam, ", "Plan: "), "Dear Sam,\n\nPlan: ");
        assert_eq!(with_prompt("Dear Sam,\n\nPlan: ", "Plan: "), "Dear Sam,\n\nPlan: ");
    }

    #[test]
    fn plan_my_week_lists_what_is_still_to_come() {
        let days = items(json!([{ "title": "Report", "interval_minutes": 60 }]), json!([{ "title": "Fair", "date": "2026-12-15" }]), d(12, 14), noon());
        let text = plan_prompt(&days, d(12, 14));
        assert!(text.contains("- Wed, Dec 16, repeats: Report\n") && !text.contains("Fair") && !text.contains("Tue"));
        assert!(plan_prompt(&[], d(12, 14)).contains("Nothing is on my calendar yet"));
    }
}
