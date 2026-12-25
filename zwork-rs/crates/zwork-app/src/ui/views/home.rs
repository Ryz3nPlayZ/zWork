//! Home: the React `TodayPage` dashboard. The day's lead card, the week at a
//! glance, today's meetings, what ran overnight, this week, how often you chat,
//! and your widgets, each a block on a grid.

use chrono::{Datelike, Timelike};

use super::dashboard::Block;
use super::*;
use crate::app::SettingsTab;
use crate::ui::page::{button, Kind, MenuItem};
use gpui_kit::component::input::Input;

/// Blocks Home has built in, and their titles; each can be hidden and shown again.
const BUILT_IN: [(&str, &str); 7] = [
    ("today", "Today"),
    ("pulse", "Week at a glance"),
    ("meetings", "Today's meetings"),
    ("overnight", "Overnight"),
    ("week", "This week"),
    ("activity", "Your chats"),
    ("starter", "Add a widget"),
];

/// Widgets to start from, from the React `TEMPLATES`.
const TEMPLATES: [(&str, &str); 5] = [
    ("World clock", "Make a widget for my Home page: a world clock for New York, London and Tokyo."),
    ("Stocks I follow", "Make a widget for my Home page: my stocks with today's price and change. The tickers are "),
    ("Habit tracker", "Make a widget for my Home page: a habit tracker for this week, one tick a day. The habits are "),
    ("Countdown", "Make a widget for my Home page: a countdown to "),
    ("Focus timer", "Make a widget for my Home page: a 25-minute focus timer with start, pause and reset."),
];
const NEW_WIDGET: &str = "Make a widget for my Home page: ";
/// Home's widest: the React `max-w-[1180px]` with its 24px sides.
const HOME_W: f32 = 1132.;
const DAY: i64 = 86_400_000;

/// "in 25 min", "in 2 h 5 min".
fn in_words(ms: i64) -> String {
    let mins = (ms + 30_000) / 60_000;
    match (mins / 60, mins % 60) {
        (0, m) => format!("in {} min", m.max(1)),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

/// Who else is in the meeting: "Noor, Emil", "Noor, Emil and 2 more".
fn people(m: &Value) -> String {
    let names: Vec<String> = m
        .get("attendees")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| pick_str(a, &["name"]).or_else(|| pick_str(a, &["email"]).map(|e| e.split('@').next().unwrap_or_default().to_string())))
        .collect();
    match names.len() {
        0..=3 => names.join(", "),
        n => format!("{} and {} more", names[..2].join(", "), n - 2),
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

/// A meeting's start and end in epoch ms; one without an end lasts 30 minutes.
fn bounds(m: &Value) -> Option<(i64, i64)> {
    let start = parse_meeting_dt(&s(m, "start"))?.timestamp_millis();
    Some((start, parse_meeting_dt(&s(m, "end")).map_or(start + 30 * 60_000, |d| d.timestamp_millis())))
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Past,
    Now,
    Next,
}

fn phase(m: &Value, now: i64) -> Phase {
    match bounds(m) {
        _ if m.get("all_day").and_then(Value::as_bool).unwrap_or(false) => Phase::Next,
        Some((_, end)) if now >= end => Phase::Past,
        Some((start, _)) if now >= start => Phase::Now,
        _ => Phase::Next,
    }
}

/// The date, then the one fact worth knowing first.
fn summary(today: &Value, now: i64, date: &str) -> String {
    let meetings = today.get("meetings").and_then(Value::as_array).cloned().unwrap_or_default();
    let next = meetings.iter().find(|m| !m.get("all_day").and_then(Value::as_bool).unwrap_or(false) && phase(m, now) != Phase::Past);
    let needs = today.pointer("/overnight/runs").and_then(Value::as_array).map_or(0, |r| r.iter().filter(|r| s(r, "status") != "done").count());
    let mut facts = vec![format!("{date}.")];
    match next {
        Some(m) if phase(m, now) == Phase::Now => facts.push(format!("{} is on now.", s(m, "title"))),
        Some(m) => facts.push(format!("Next up: {} at {}.", s(m, "title"), bounds(m).map_or_else(String::new, |(a, _)| time_of_ms(a)))),
        None if today.pointer("/calendar/state").and_then(Value::as_str) == Some("connected") => facts.push("No more meetings today.".into()),
        None => {}
    }
    match needs {
        0 => {}
        1 => facts.push("One overnight job needs a look.".into()),
        n => facts.push(format!("{n} overnight jobs need a look.")),
    }
    facts.join(" ")
}

/// A small label with a coloured dot, from the React `Badge`.
fn status_badge(p: &Palette, label: &str, tone: Tone) -> AnyElement {
    let c = match tone {
        Tone::Success => p.success,
        Tone::Warning => p.warning,
        Tone::Error => p.error,
        _ => p.info,
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(alpha(c, 0.3))
        .bg(alpha(c, 0.1))
        .text_size(px(10.5))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink)
        .child(div().size(px(6.)).rounded_full().bg(c))
        .child(label.to_string())
        .into_any_element()
}

/// One quiet line inside a block that has nothing to show.
fn today_empty_line(p: &Palette, text: &str) -> Div {
    div().px(px(14.)).pb(px(14.)).text_size(px(12.5)).line_height(px(19.)).text_color(p.ink_soft).child(text.to_string())
}

/// A big number with its caption, as the week and chat tiles lead with.
fn big_number(p: &Palette, n: usize, caption: impl Into<SharedString>) -> Div {
    div()
        .min_w(px(0.))
        .child(div().text_size(px(36.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(n.to_string()))
        .child(div().mt(px(6.)).text_size(px(12.)).line_height(px(17.)).text_color(p.ink_soft).child(caption.into()))
}

impl Root {
    fn go(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        clear_hover_state();
        self.open_view(view, window, cx);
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

    fn home_hide(&mut self, id: &str, show: bool, cx: &mut Context<Self>) {
        self.prefs.home_hidden.retain(|h| h != id);
        if !show {
            self.prefs.home_hidden.push(id.to_string());
        }
        self.prefs.save(&self.prefs_path);
        cx.notify();
    }

    fn hide_item(&self, id: &'static str) -> MenuItem {
        page::menu_item("Hide from Home", IconName::EyeOff, move |this, _, cx| this.home_hide(id, false, cx))
    }

    /// Opens the meeting's notes, making them first when there are none yet.
    fn meeting_notes(&mut self, m: &Value) {
        let id = s(m, "note_id");
        let day = bounds(m).and_then(|(a, _)| chrono::DateTime::from_timestamp_millis(a)).map(|d| d.with_timezone(&chrono::Local).format(", %b %-d").to_string());
        let body = json!({ "title": format!("{}{}", s(m, "title"), day.unwrap_or_default()), "meeting": m.get("note_ref") });
        let (api, tx) = (self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let r = if id.is_empty() { api.post("/api/notes", body).await } else { api.get(&format!("/api/notes/{}", crate::api::urlencode(&id))).await };
            let note = r.ok().and_then(|v| v.get("note").filter(|n| !n.is_null()).cloned()).ok_or_else(|| "Couldn't open the notes.".to_string());
            let _ = tx.send(AppEvent::PrepDone(note)).await;
        });
    }

    // ── The lead card ──

    /// Ink card at the top: the meeting that's on or next, three counts, and a box to ask zWork.
    fn today_card(&self, now: i64, jobs_today: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let soft = alpha(p.paper, 0.8);
        let timed: Vec<(Value, i64, i64)> = self
            .today
            .get("meetings")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|m| !m.get("all_day").and_then(Value::as_bool).unwrap_or(false))
            .filter_map(|m| bounds(m).map(|(a, b)| (m.clone(), a, b)))
            .filter(|(_, _, end)| *end > now)
            .collect();
        let left = timed.len();
        let next = timed.first();
        let on = next.is_some_and(|(_, start, _)| *start <= now);
        let label = match next {
            None => "Rest of today".to_string(),
            Some((_, _, end)) if on => format!("On now, until {}", time_of_ms(*end)),
            Some((_, start, _)) => format!("Next up, {}", in_words(start - now)),
        };
        let lead = div().flex_1().min_w(px(240.)).child(div().text_size(px(13.)).line_height(px(18.)).text_color(soft).child(label));
        let lead = match next {
            Some((m, start, _)) => lead
                .child(div().mt(px(4.)).text_size(px(40.)).line_height(px(40.)).font_weight(FontWeight::SEMIBOLD).text_color(p.paper).child(if on { "Now".into() } else { time_of_ms(*start) }))
                .child(div().mt(px(8.)).truncate().text_size(px(15.)).line_height(px(22.)).font_weight(FontWeight::MEDIUM).text_color(p.paper).child(s(m, "title"))),
            None => {
                let clear = if self.today.pointer("/calendar/state").and_then(Value::as_str) == Some("not_connected") {
                    "Connect Google Calendar to see your meetings here."
                } else {
                    "Your calendar is clear."
                };
                lead.child(div().mt(px(4.)).text_size(px(32.)).line_height(px(40.)).font_weight(FontWeight::SEMIBOLD).text_color(p.paper).child("Nothing scheduled"))
                    .child(div().mt(px(4.)).text_size(px(13.)).text_color(soft).child(clear))
            }
        };
        let inbox = self.today.get("inbox_unread").and_then(Value::as_u64).unwrap_or(0) as usize;
        let count = |id: &'static str, value: usize, label: &str, go: Option<View>, cx: &mut Context<Self>| -> AnyElement {
            let inner = |d: Stateful<Div>| {
                d.flex()
                    .flex_col()
                    .min_w(px(0.))
                    .rounded(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .child(div().text_size(px(28.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD).text_color(p.paper).child(value.to_string()))
                    .child(div().mt(px(6.)).text_size(px(12.)).line_height(px(16.)).text_color(soft).child(label.to_string()))
            };
            match go {
                Some(view) => page::done(inner(page::clickable(id, label.to_string(), &p, cx, move |this, w, cx| this.go(view, w, cx))).hover(move |st| st.bg(alpha(p.paper, 0.1)))),
                None => inner(div().id(id)).into_any_element(),
            }
        };
        let counts = div()
            .flex()
            .gap(px(4.))
            .child(count("today_count_meetings", left, if left == 1 { "meeting left" } else { "meetings left" }, None, cx))
            .child(count("today_count_jobs", jobs_today, if jobs_today == 1 { "job today" } else { "jobs today" }, Some(View::Scheduled), cx))
            .child(count("today_count_inbox", inbox, "in Inbox", Some(View::Inbox), cx));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .px(px(16.))
            .pb(px(16.))
            .child(div().flex().flex_wrap().items_end().justify_between().gap_x(px(32.)).gap_y(px(16.)).child(lead).child(counts))
            .child(self.ink_ask_box(cx))
            .into_any_element()
    }

    /// Ask straight from Home: a new chat with the question already sent.
    fn ink_ask_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let filled = !self.home_ask_input.read(cx).value().trim().is_empty();
        let send = page::clickable("home_ask_send", "Ask", &p, cx, |this, w, cx| this.send_home_ask(w, cx))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded(px(8.))
            .bg(p.ink)
            .when(!filled, |d| d.opacity(0.4).cursor_not_allowed())
            .child(widgets::icon(IconName::ArrowUp, p.paper, 16.));
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(12.))
            .bg(p.paper)
            .p(px(4.))
            .pl(px(6.))
            .child(div().flex_1().min_w(px(0.)).child(Input::new(&self.home_ask_input).appearance(false).bordered(false).focus_bordered(false).aria_label("Ask zWork")))
            .child(page::done(send))
            .into_any_element()
    }

    // ── The week at a glance ──

    /// How full each day is: one stacked bar a day, meetings blue and jobs terracotta.
    fn week_pulse(&self, now: chrono::DateTime<chrono::Local>, next: bool) -> AnyElement {
        let p = self.palette;
        let counts = self.week_counts(i64::from(next));
        let start = now.date_naive() - chrono::Days::new(u64::from(now.weekday().num_days_from_monday())) + chrono::Days::new(if next { 7 } else { 0 });
        let meetings: usize = counts.iter().map(|c| c.0).sum();
        let jobs: usize = counts.iter().map(|c| c.1).sum();
        let busiest = (0..7).max_by_key(|&i| (counts[i].0 + counts[i].1, std::cmp::Reverse(i))).unwrap_or(0);
        let caption = if meetings + jobs == 0 {
            "Nothing planned yet".to_string()
        } else {
            format!("things planned, most on {}", (start + chrono::Days::new(busiest as u64)).format("%a"))
        };
        let legend = |c: Rgba, n: usize, one: &str, many: &str| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().size(px(8.)).rounded_full().bg(c))
                .child(div().text_color(p.ink).child(n.to_string()))
                .child(if n == 1 { one.to_string() } else { many.to_string() })
        };
        let top = counts.iter().map(|c| c.0 + c.1).max().unwrap_or(0).max(1) as f32;
        let mut bars = div().flex().items_end().h(px(112.)).pt(px(4.)).pb(px(18.)).gap(px(0.));
        for (i, (m, j)) in counts.iter().enumerate() {
            let day = start + chrono::Days::new(i as u64);
            let today = day == now.date_naive();
            let h = 90.;
            let seg = |n: usize| n as f32 / top * h;
            let mut bar = div().flex().flex_col().justify_end().h(px(h)).w(relative(0.78)).mx_auto();
            if *j > 0 {
                bar = bar.child(div().h(px(seg(*j))).rounded_t(px(4.)).bg(p.chart_2).when(*m > 0, |d| d.border_b_2().border_color(p.paper_raised)));
            }
            if *m > 0 {
                bar = bar.child(div().h(px(seg(*m))).bg(p.chart_1).when(*j == 0, |d| d.rounded_t(px(4.))));
            }
            bars = bars.child(
                div().relative().flex_1().flex().flex_col().items_center().justify_end().h_full().child(bar).child(
                    div()
                        .absolute()
                        .bottom(px(-18.))
                        .text_size(px(11.))
                        .font_weight(if today { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                        .text_color(if today { p.ink } else { p.ink_muted })
                        .child(day.format("%a").to_string().chars().next().unwrap_or(' ').to_string()),
                ),
            );
        }
        div()
            .px(px(16.))
            .pb(px(16.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(12.))
                    .child(big_number(&p, meetings + jobs, caption))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_col()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .text_color(p.ink_soft)
                            .child(legend(p.chart_1, meetings, "meeting", "meetings"))
                            .child(legend(p.chart_2, jobs, "job", "jobs")),
                    ),
            )
            .child(div().mt(px(12.)).child(bars))
            .into_any_element()
    }

    // ── Today's meetings ──

    fn meetings_list(&self, now: i64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let meetings = self.today.get("meetings").and_then(Value::as_array).cloned().unwrap_or_default();
        let calendar = self.today.pointer("/calendar/state").and_then(Value::as_str).unwrap_or_default().to_string();
        if meetings.is_empty() {
            let text = match calendar.as_str() {
                "not_connected" => "Connect Google Calendar to see today's meetings here.".to_string(),
                "error" => self.today.pointer("/calendar/error").and_then(Value::as_str).unwrap_or("zWork couldn't read your calendar.").to_string(),
                _ => "Nothing on your calendar today.".to_string(),
            };
            let connect = (calendar == "not_connected").then(|| {
                button("today_connect", "Connect", Kind::Secondary).icon(IconName::CalendarDays).on(&p, window, cx, |this, w, cx| {
                    this.go(View::Settings, w, cx);
                    this.open_settings_tab(SettingsTab::Connectors, cx);
                })
            });
            return div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(8.))
                .px(px(14.))
                .pb(px(14.))
                .child(div().flex_1().min_w(px(0.)).text_size(px(12.5)).text_color(p.ink_soft).child(text))
                .children(connect)
                .into_any_element();
        }
        let mut list = div().flex().flex_col().border_t_1().border_color(p.line_soft);
        for (i, m) in meetings.iter().enumerate() {
            let ph = phase(m, now);
            let ink = if ph == Phase::Past { p.ink_soft } else { p.ink };
            let all_day = m.get("all_day").and_then(Value::as_bool).unwrap_or(false);
            let key = format!("today_meeting_{}", s(m, "id"));
            let open = ui_expanded(&key);
            let place = [people(m), s(m, "location")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
            let second = if !place.is_empty() {
                place
            } else if s(m, "source") == "zwork" {
                "On your zWork calendar".into()
            } else {
                "Just you".into()
            };
            let link = s(m, "link");
            let video = link.contains("meet.google") || link.contains("zoom");
            let has_past = m.get("past_notes").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
            let mut tools = div().flex().flex_none().items_center();
            if !link.is_empty() && ph != Phase::Past {
                let url = link.clone();
                let (icon, label) = if video { (IconName::Video, "Join") } else { (IconName::ExternalLink, "Open") };
                tools = tools.child(page::icon_button(format!("{key}_link"), icon, format!("{label} {}", s(m, "title")), &p, window, cx, move |_, _, _| {
                    let _ = crate::open::open_url(&url);
                }));
            }
            if ph != Phase::Past && (MAIL_VISIBLE || has_past) {
                let busy = Root::today_prep_busy(&s(m, "id"));
                let meeting = m.clone();
                tools = tools.child(page::icon_button(format!("{key}_prep"), IconName::Sparkles, if busy { "Preparing a brief" } else { "Prep me for this" }, &p, window, cx, move |this, _, cx| {
                    this.today_prep(&meeting, cx)
                }));
            }
            let meeting = m.clone();
            let notes = if s(m, "note_id").is_empty() { "Take notes" } else { "Open notes" };
            tools = tools.child(page::icon_button(format!("{key}_notes"), IconName::NotebookPen, notes, &p, window, cx, move |this, _, _| this.meeting_notes(&meeting)));
            let title = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w(px(0.))
                .child(div().min_w(px(0.)).truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(ink).child(s(m, "title")))
                .when(ph == Phase::Now, |d| d.child(status_badge(&p, "Now", Tone::Success)));
            let toggle = key.clone();
            let head = page::done(
                page::clickable(format!("{key}_open"), s(m, "title"), &p, cx, move |_, _, cx| {
                    ui_toggle(&toggle);
                    cx.notify();
                })
                .flex_1()
                .min_w(px(0.))
                .rounded(px(6.))
                .child(title)
                .child(div().truncate().text_size(px(12.)).line_height(px(17.)).text_color(p.ink_soft).child(second)),
            );
            let when = if all_day {
                "All day".to_string()
            } else {
                bounds(m).map_or_else(String::new, |(a, b)| format!("{} – {}", time_of_ms(a), time_of_ms(b)))
            };
            let mut row = div()
                .flex()
                .flex_col()
                .when(i > 0, |d| d.border_t_1().border_color(p.line_soft))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .py(px(6.))
                        .pl(px(14.))
                        .pr(px(8.))
                        .child(div().flex_none().w(px(64.)).text_size(px(12.)).text_color(ink).child(if all_day { "All day".into() } else { bounds(m).map_or_else(String::new, |(a, _)| time_of_ms(a)) }))
                        .child(head)
                        .child(tools),
                );
            if open {
                let notes = m.get("past_notes").and_then(Value::as_array).cloned().unwrap_or_default();
                let mut more = div().flex().flex_col().gap(px(4.)).pb(px(10.)).pl(px(90.)).pr(px(14.)).text_size(px(12.5)).text_color(p.ink_soft).child(when);
                if notes.is_empty() {
                    more = more.child("No earlier notes about this one.");
                }
                for n in notes {
                    let excerpt = s(&n, "excerpt");
                    let line = if excerpt.is_empty() { s(&n, "title") } else { format!("{}: {excerpt}", s(&n, "title")) };
                    let note = json!({ "note_id": s(&n, "id") });
                    more = more.child(page::done(
                        page::clickable(format!("{key}_note_{}", s(&n, "id")), line.clone(), &p, cx, move |this, _, _| this.meeting_notes(&note))
                            .rounded(px(6.))
                            .truncate()
                            .hover(move |st| st.text_color(p.ink))
                            .child(line),
                    ));
                }
                row = row.child(more);
            }
            list = list.child(row);
        }
        list.into_any_element()
    }

    // ── Overnight ──

    fn overnight(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let runs = self.today.pointer("/overnight/runs").and_then(Value::as_array).cloned().unwrap_or_default();
        if runs.is_empty() {
            return today_empty_line(&p, "No scheduled jobs ran. Jobs you schedule report here the next morning.").into_any_element();
        }
        let mut list = div().flex().flex_col().border_t_1().border_color(p.line_soft);
        for (i, r) in runs.iter().enumerate() {
            let id = s(r, "task_id");
            let key = format!("today_run_{id}");
            let open = ui_expanded(&key);
            let (icon, tone, badge) = match s(r, "status").as_str() {
                "failed" => (IconName::TriangleAlert, Tone::Error, "Didn't finish"),
                "needs_you" => (IconName::Moon, Tone::Warning, "Needs your OK"),
                _ => (IconName::Check, Tone::Neutral, "Done"),
            };
            let ran = time_of_ms(r.get("ran_at").and_then(Value::as_i64).unwrap_or(0));
            let headline = pick_str(r, &["headline"]).unwrap_or_else(|| "Ran".into());
            let headline = headline.trim_start_matches(inbox::OK_PREFIX).to_string();
            let toggle = key.clone();
            let head = page::done(
                page::clickable(format!("{key}_open"), s(r, "title"), &p, cx, move |_, _, cx| {
                    ui_toggle(&toggle);
                    cx.notify();
                })
                .flex_1()
                .min_w(px(0.))
                .rounded(px(8.))
                .child(div().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(s(r, "title")))
                .child(div().truncate().text_size(px(12.)).line_height(px(17.)).text_color(p.ink_soft).child(format!("{ran}, {headline}"))),
            );
            let mut row = div().flex().flex_col().when(i > 0, |d| d.border_t_1().border_color(p.line_soft)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .child(icon_tile(&p, icon, tone, false))
                    .child(head)
                    .child(status_badge(&p, badge, if tone == Tone::Neutral { Tone::Success } else { tone })),
            );
            if open {
                let summary = s(r, "summary");
                let chat = s(r, "chat_id");
                let needs = s(r, "status") == "needs_you";
                let mut more = div().flex().flex_col().gap(px(12.)).px(px(14.)).pb(px(14.)).pl(px(58.));
                if !summary.is_empty() {
                    more = more.child(div().max_w(px(620.)).text_size(px(13.)).text_color(p.ink_soft).child(crate::ui::markdown_view::render_markdown(&summary, &p, &format!("{key}_md"), None, window, cx)));
                }
                let sources = r.get("sources").and_then(Value::as_array).cloned().unwrap_or_default();
                if !sources.is_empty() {
                    let mut list = div().flex().flex_col().gap(px(2.)).child(div().mb(px(4.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.ink_soft).child("What it checked"));
                    for (j, src) in sources.iter().enumerate() {
                        let label = s(src, "label");
                        let line = div().truncate().text_size(px(12.5)).text_color(p.ink_soft);
                        list = list.child(match pick_str(src, &["url"]) {
                            Some(url) => page::done(
                                page::clickable(format!("{key}_src_{j}"), label.clone(), &p, cx, move |_, _, _| {
                                    let _ = crate::open::open_url(&url);
                                })
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(p.ink_soft)
                                .hover(move |st| st.text_color(p.ink).underline())
                                .child(label),
                            ),
                            None => line.child(label).into_any_element(),
                        });
                    }
                    more = more.child(list);
                }
                let mut buttons = div().flex().gap(px(8.));
                if !chat.is_empty() {
                    buttons = buttons.child(button(format!("{key}_chat"), "See the full run", Kind::Secondary).on(&p, window, cx, move |this, w, cx| this.open_chat(&chat, w, cx)));
                }
                if needs {
                    buttons = buttons.child(button(format!("{key}_inbox"), "Open Inbox", Kind::Primary).on(&p, window, cx, |this, w, cx| this.go(View::Inbox, w, cx)));
                }
                row = row.child(more.child(buttons));
            }
            list = list.child(row);
        }
        list.into_any_element()
    }

    // ── Your chats ──

    /// Chats started per day over 13 or 26 weeks, a column per week, darker for busier days.
    fn chat_heatmap(&self, now: chrono::DateTime<chrono::Local>, long: bool, width: f32) -> AnyElement {
        let p = self.palette;
        let weeks = if long { 26 } else { 13 };
        let monday = now.date_naive() - chrono::Days::new(u64::from(now.weekday().num_days_from_monday()));
        let first = week::midnight_ms(&chrono::Local, monday - chrono::Days::new(7 * (weeks - 1)));
        let now_ms = now.timestamp_millis();
        let ms = |t: i64| if t < 1_000_000_000_000 { t * 1000 } else { t };
        let mut counts = vec![0usize; weeks as usize * 7];
        for c in &self.chat_summaries {
            let i = (ms(c.created_at) - first).div_euclid(DAY);
            if (0..counts.len() as i64).contains(&i) {
                counts[i as usize] += 1;
            }
        }
        let month = self.chat_summaries.iter().filter(|c| now_ms - ms(c.created_at) < 30 * DAY).count();
        let max = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
        // Four steps of ink plus an empty well: one hue.
        let shade = |n: usize| if n == 0 { 0.07 } else { 0.25 + 0.75 * ((n as f32 / max) * 3.).ceil() / 3. };
        let today = ((now_ms - first).div_euclid(DAY)) as usize;
        let gap = 2.;
        let cell = ((width - gap * (weeks - 1) as f32) / weeks as f32).max(4.);
        let mut grid = div().flex().gap(px(gap)).mt(px(12.));
        for w in 0..weeks as usize {
            let mut col = div().flex().flex_col().gap(px(gap));
            for d in 0..7 {
                let i = w * 7 + d;
                let well = div().size(px(cell)).rounded(px(2.));
                col = col.child(if i > today {
                    well
                } else {
                    well.bg(alpha(p.ink, shade(counts[i]))).when(i == today, |d| d.border_1().border_color(p.ink))
                });
            }
            grid = grid.child(col);
        }
        let mut legend = div().mt(px(8.)).flex().items_center().justify_end().gap(px(4.)).text_size(px(11.)).text_color(p.ink_soft).child("Fewer");
        for step in 0..4 {
            legend = legend.child(div().size(px(8.)).rounded(px(2.)).bg(alpha(p.ink, if step == 0 { 0.07 } else { 0.25 + 0.25 * step as f32 })));
        }
        let caption = match month {
            0 => "No chats in the last 30 days",
            1 => "chat in the last 30 days",
            _ => "chats in the last 30 days",
        };
        div().px(px(16.)).pb(px(16.)).child(big_number(&p, month, caption)).child(grid).child(legend.child("More")).into_any_element()
    }

    // ── The page ──

    pub(crate) fn render_today(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let name = pick_str(&self.today, &["name"]).or_else(|| self.user.as_ref().and_then(|u| pick_str(u, &["name"]))).unwrap_or_default();
        let first = name.split_whitespace().next().unwrap_or_default().to_string();
        let now = chrono::Local::now();
        let now_ms = now.timestamp_millis();
        let date = now.format("%A, %B %-d").to_string();
        let width = self.page_width(HOME_W + 48., window);
        let hidden = |id: &str| self.prefs.home_hidden.iter().any(|h| h == id);

        let mut blocks: Vec<Block> = Vec::new();
        let ready = !self.today.is_null();
        let block = |id: &str, title: &str, body: AnyElement| Block {
            id: id.into(),
            title: title.to_string().into(),
            meta: None,
            actions: Vec::new(),
            menu: Vec::new(),
            ink: false,
            body,
        };
        if ready {
            let pick = |key: &'static str| ui_expanded(key);
            let jobs_today = self.week_counts(0).get(now.weekday().num_days_from_monday() as usize).map_or(0, |c| c.1);
            blocks.push(Block { ink: true, menu: vec![self.hide_item("today")], ..block("today", "Today", self.today_card(now_ms, jobs_today, cx)) });
            let next = pick("home_pulse_next");
            let which = segmented("home_pulse", &[(false, "This", None), (true, "Next", None)], &next, &p, cx, |_, v, _, cx| {
                ui_set_expanded("home_pulse_next", v);
                cx.notify();
            });
            blocks.push(Block { actions: vec![which], menu: vec![self.hide_item("pulse")], ..block("pulse", "Week at a glance", self.week_pulse(now, next)) });
            let upcoming = self.today.get("meetings").and_then(Value::as_array).map_or(0, |m| m.iter().filter(|m| phase(m, now_ms) != Phase::Past).count());
            blocks.push(Block {
                meta: (upcoming > 0).then(|| format!("{upcoming} to go")),
                menu: vec![self.hide_item("meetings")],
                ..block("meetings", "Today's meetings", self.meetings_list(now_ms, window, cx))
            });
            if let Some(mail) = self.home_mail(window, cx) {
                blocks.push(Block { menu: vec![self.hide_item("waiting")], ..block("waiting", "Waiting on you", mail) });
            }
            let runs = self.today.pointer("/overnight/runs").and_then(Value::as_array).map_or(0, Vec::len);
            let label = self.today.pointer("/overnight/label").and_then(Value::as_str).unwrap_or("Overnight").to_string();
            blocks.push(Block {
                meta: (runs > 0).then(|| runs.to_string()),
                menu: vec![self.hide_item("overnight")],
                ..block("overnight", &label, self.overnight(window, cx))
            });
            let week = div().px(px(16.)).pb(px(16.)).child(self.render_week(Some(super::dashboard::block_width("week", width) - 32.), window, cx)).into_any_element();
            blocks.push(Block { menu: vec![self.hide_item("week")], ..block("week", "This week", week) });
            let long = pick("home_chats_long");
            let span = segmented("home_chats", &[(false, "3 mo", None), (true, "6 mo", None)], &long, &p, cx, |_, v, _, cx| {
                ui_set_expanded("home_chats_long", v);
                cx.notify();
            });
            let tile = super::dashboard::block_width("activity", width);
            blocks.push(Block { actions: vec![span], menu: vec![self.hide_item("activity")], ..block("activity", "Your chats", self.chat_heatmap(now, long, tile - 32.)) });
        }
        let widgets = self.home_widget_blocks(window, cx);
        let no_widgets = widgets.as_ref().is_some_and(Vec::is_empty);
        blocks.extend(widgets.unwrap_or_default());
        if no_widgets {
            blocks.push(Block { menu: vec![self.hide_item("starter")], ..block("starter", "Add a widget", self.widget_starter(window, cx)) });
        }
        blocks.retain(|b| !hidden(&b.id));

        let content = if !ready && self.today_failed {
            page::empty_state(&p, "Home didn't load", "Couldn't load Home. The local service may still be starting.", Some(button("today_retry", "Try again", Kind::Secondary).on(&p, window, cx, |this, _, cx| this.reload_home(false, cx))))
        } else if !ready {
            page::loading_row("today_loading", "Looking at your day…", &p)
        } else {
            self.dashboard(blocks, width, window, cx)
        };

        let mut items: Vec<MenuItem> = Vec::new();
        for (id, title) in BUILT_IN {
            if hidden(id) && (id != "starter" || no_widgets) {
                items.push(page::menu_item(format!("Show {}", title.to_lowercase()), IconName::Eye, move |this, _, cx| this.home_hide(id, true, cx)));
            }
        }
        let shown = items.len();
        for (i, (label, prompt)) in TEMPLATES.into_iter().enumerate() {
            items.push(page::menu_item(label, IconName::LayoutGrid, move |this, w, cx| this.ask_in_new_chat(prompt, w, cx)).divider_above(i == 0 && shown > 0));
        }
        items.push(page::menu_item("Describe your own", IconName::MessageSquare, |this, w, cx| this.ask_in_new_chat(NEW_WIDGET, w, cx)));
        items.push(
            page::menu_item("Reset layout", IconName::RotateCcw, |this, _, cx| {
                this.prefs.home_hidden.clear();
                this.prefs.save(&this.prefs_path);
                cx.notify();
            })
            .divider_above(true),
        );
        let add = page::button_menu(button("today_add_home", "Add to Home", Kind::Secondary).icon(IconName::Plus), items, &p, window, cx);
        let refresh = page::outline_icon_button("today_refresh", IconName::RefreshCw, "Refresh", &p, window, cx, |this, _, cx| this.reload_home(true, cx));
        let subtitle = if ready { summary(&self.today, now_ms, &date) } else { date };
        page::page_shell("today_scroll", greeting(now.hour(), &first), subtitle)
            .width(HOME_W)
            .action(add)
            .action(refresh)
            .body(self, content, window, cx)
    }

    /// Shown while there are no widgets yet: what a widget is, and a few to start from.
    fn widget_starter(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut buttons = div().flex().flex_wrap().gap(px(6.));
        for (label, prompt) in TEMPLATES {
            buttons = buttons.child(button(format!("starter_{label}"), label, Kind::Secondary).on(&p, window, cx, move |this, w, cx| this.ask_in_new_chat(prompt, w, cx)));
        }
        buttons = buttons.child(button("starter_own", "Describe your own", Kind::Primary).icon(IconName::Plus).on(&p, window, cx, |this, w, cx| this.ask_in_new_chat(NEW_WIDGET, w, cx)));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(10.))
            .px(px(14.))
            .pb(px(14.))
            .child(div().flex_1().min_w(px(220.)).text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_soft).child("Describe a widget in chat and zWork builds it here. Start from one of these, or say what you want."))
            .child(buttons)
            .into_any_element()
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

    fn meeting(title: &str, a: &str, b: &str) -> Value {
        json!({ "title": title, "start": format!("2026-12-22T{a}:00"), "end": format!("2026-12-22T{b}:00") })
    }

    #[test]
    fn says_when_and_with_whom() {
        assert_eq!(in_words(200 * 60_000), "in 3 h 20 min");
        assert_eq!(in_words(120 * 60_000), "in 2 h");
        assert_eq!(in_words(1_000), "in 1 min");
        let with = |n: &[&str]| people(&json!({ "attendees": n.iter().map(|e| json!({ "email": e, "name": "" })).collect::<Vec<_>>() }));
        assert_eq!(with(&[]), "");
        assert_eq!(with(&["noor@x.eu", "emil@x.eu"]), "noor, emil");
        assert_eq!(with(&["a@x", "b@x", "c@x", "d@x"]), "a, b and 2 more");
        assert_eq!(greeting(9, "Robin"), "Good morning, Robin");
        assert_eq!(greeting(2, ""), "Good evening");
    }

    #[test]
    fn the_subtitle_names_what_is_next() {
        let today = json!({ "meetings": [meeting("Budget", "09:00", "09:30"), meeting("Review", "14:00", "15:00")], "overnight": { "runs": [{ "status": "failed" }] } });
        assert_eq!(summary(&today, at("10:00"), "Tuesday, December 22"), format!("Tuesday, December 22. Next up: Review at {}. One overnight job needs a look.", time_of_ms(at("14:00"))));
        assert_eq!(summary(&today, at("14:30"), "Tuesday"), "Tuesday. Review is on now. One overnight job needs a look.");
        let clear = json!({ "meetings": [], "calendar": { "state": "connected" }, "overnight": { "runs": [] } });
        assert_eq!(summary(&clear, at("10:00"), "Tuesday"), "Tuesday. No more meetings today.");
    }
}
