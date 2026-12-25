//! Scheduled tasks: the list, one task's row and the dialog to add or edit one.

use super::*;
use std::time::Instant;

const DAY_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const DAY_LONG: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Starting points under the list, editable before saving: React's `IDEAS`.
/// (icon, title, blurb, prompt, time, weekdays with 0 = Sunday)
const IDEAS: [(IconName, &str, &str, &str, &str, &[u64]); 4] = [
    (
        IconName::Mail,
        "Morning email summary",
        "The emails that need a reply, every weekday before you start",
        "Look through the emails I got since yesterday morning. List the ones that need a reply or have a deadline: who sent it, what they need, and by when. Skip newsletters and notifications.",
        "08:00",
        &[1, 2, 3, 4, 5],
    ),
    (
        IconName::ReceiptText,
        "Bills and receipts",
        "A Monday table of what's due and when",
        "Search my email from the past week for invoices, bills and receipts. Make a table with who it's from, the amount and the due date, and point out anything due in the next 7 days.",
        "09:00",
        &[1],
    ),
    (
        IconName::CalendarDays,
        "Next week at a glance",
        "Friday afternoon: next week's meetings and clashes",
        "Look at my calendar for next week. List each day's meetings with the time and who's coming, and point out clashes, back-to-back days and anything I should prepare for.",
        "16:00",
        &[5],
    ),
    (
        IconName::ListChecks,
        "Weekly wrap-up",
        "What you worked on this week, ready to paste into a status update",
        "Using my sent emails and calendar from this week, write a short summary of what I worked on and what's still open, as bullet points I could paste into a status update.",
        "17:00",
        &[5],
    ),
];

fn describe_interval(minutes: u64) -> String {
    if minutes < 60 {
        return format!("Every {minutes} minutes");
    }
    match (minutes / 60, minutes % 60) {
        (1, 0) => "Every hour".into(),
        (h, 0) => format!("Every {h} hours"),
        (h, m) => format!("Every {h} h {m} min"),
    }
}

fn describe_days(days: &[u64]) -> String {
    let mut d: Vec<u64> = days.iter().map(|d| d % 7).collect();
    d.sort_unstable();
    d.dedup();
    match d.as_slice() {
        [] | [_, _, _, _, _, _, _] => "Every day".into(),
        [1, 2, 3, 4, 5] => "Weekdays".into(),
        [0, 6] => "Weekends".into(),
        [one] => format!("{}s", DAY_LONG[*one as usize]),
        _ => d.iter().map(|i| DAY_SHORT[*i as usize]).collect::<Vec<_>>().join(", "),
    }
}

/// "Weekdays at 9:00 AM", "Every 2 hours", "When an email from acme.com arrives": React's `describeSchedule`.
pub(super) fn schedule_summary(t: &Value) -> String {
    if t.get("trigger_type").and_then(Value::as_str) == Some("email") {
        let from = s(t, "email_from");
        let about = s(t, "email_subject_contains");
        let from = if from.is_empty() { String::new() } else { format!(" from {from}") };
        let about = if about.is_empty() { String::new() } else { format!(" about “{about}”") };
        return format!("When an email{from}{about} arrives");
    }
    if let Some(m) = t.get("interval_minutes").and_then(Value::as_u64).filter(|m| *m > 0) {
        return describe_interval(m);
    }
    let time = s(t, "daily_time");
    if !time.is_empty() {
        let days: Vec<u64> = t.get("daily_weekdays").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect();
        return format!("{} at {}", describe_days(&days), crate::clock::clock_text(&time));
    }
    "On a schedule".into()
}

fn clock_of(d: chrono::DateTime<chrono::Local>) -> String {
    crate::clock::clock_text(&d.format("%H:%M").to_string())
}

/// When the next run is: "in 12 min", "today at 3:00 PM", "Monday at 9:00 AM": React's `formatNext`.
fn format_next(ms: i64, now: chrono::DateTime<chrono::Local>) -> String {
    use chrono::Datelike;
    let Some(at) = chrono::DateTime::from_timestamp_millis(ms).filter(|_| ms > 0).map(|d| d.with_timezone(&chrono::Local)) else {
        return "not set".into();
    };
    let diff = ms - now.timestamp_millis();
    if diff < 60_000 {
        return "any moment now".into();
    }
    if diff < 3_600_000 {
        return format!("in {} min", (diff + 30_000) / 60_000);
    }
    match (at.date_naive() - now.date_naive()).num_days() {
        0 => format!("today at {}", clock_of(at)),
        1 => format!("tomorrow at {}", clock_of(at)),
        d if d < 7 => format!("{} at {}", DAY_LONG[at.weekday().num_days_from_sunday() as usize], clock_of(at)),
        _ => format!("{} at {}", at.format("%b %-d"), clock_of(at)),
    }
}

/// How long ago it ran: "just now", "5 min ago", "an hour ago", "yesterday": React's `formatAgo`.
fn format_ago(ms: i64, now: chrono::DateTime<chrono::Local>) -> String {
    let diff = now.timestamp_millis() - ms;
    if diff < 60_000 {
        return "just now".into();
    }
    if diff < 3_600_000 {
        return format!("{} min ago", diff / 60_000);
    }
    let at = chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local)).unwrap_or(now);
    match (now.date_naive() - at.date_naive()).num_days() {
        0 if diff / 3_600_000 == 1 => "an hour ago".into(),
        0 => format!("{} hours ago", diff / 3_600_000),
        1 => "yesterday".into(),
        d if d < 7 => format!("{d} days ago"),
        _ => at.format("%b %-d").to_string(),
    }
}

impl Root {
    /// Opens the New / Edit scheduled task dialog; `task` None = a blank new one.
    pub fn open_schedule_form(&mut self, task: Option<&Value>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_schedule_draft(task.cloned().unwrap_or_else(|| json!({})), task.is_some(), window, cx);
    }

    /// The dialog filled from `t`: a task to edit, or a new one started from a suggestion or the describe box.
    fn open_schedule_draft(&mut self, t: Value, editing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let task = editing.then_some(&t);
        let timing = schedule::timing_from_task(&t);
        let title = s(&t, "title");
        let prompt = s(&t, "prompt");
        self.sched_form = Some(schedule::Form {
            edit_id: task.map(|t| s(t, "id")),
            email: t.get("trigger_type").and_then(Value::as_str) == Some("email"),
            only_changes: t.get("only_when_changed").and_then(Value::as_bool).unwrap_or(false),
            enabled: t.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            error: None,
            busy: false,
            timing: timing.clone(),
        });
        self.schedule_title_input.update(cx, |st, cx| st.set_value(title, window, cx));
        self.schedule_prompt_input.update(cx, |st, cx| st.set_value(prompt, window, cx));
        self.schedule_interval_input.update(cx, |st, cx| st.set_value(timing.amount, window, cx));
        self.schedule_time_input.update(cx, |st, cx| st.set_value(timing.time, window, cx));
        cx.notify();
    }

    fn submit_schedule_form(&mut self, cx: &mut Context<Self>) {
        let Some(mut form) = self.sched_form.clone() else { return };
        if form.busy {
            return;
        }
        let prompt = self.schedule_prompt_input.read(cx).value().trim().to_string();
        let typed = self.schedule_title_input.read(cx).value().trim().to_string();
        form.timing.amount = self.schedule_interval_input.read(cx).value().trim().to_string();
        form.timing.time = self.schedule_time_input.read(cx).value().trim().to_string();
        let fail = |this: &mut Self, msg: String, cx: &mut Context<Self>| {
            if let Some(f) = this.sched_form.as_mut() {
                f.error = Some(msg);
            }
            cx.notify();
        };
        if prompt.is_empty() {
            return fail(self, "Say what zWork should do.".into(), cx);
        }
        let mut body = json!({
            "title": if typed.is_empty() { schedule::name_from(&prompt) } else { typed },
            "prompt": prompt,
            "enabled": form.enabled,
            "only_when_changed": form.only_changes,
        });
        if !form.email {
            match schedule::trigger_fields(&form.timing, form.edit_id.is_some()) {
                Ok(Value::Object(m)) => body.as_object_mut().unwrap().extend(m),
                Ok(_) => {}
                Err(e) => return fail(self, e, cx),
            }
        }
        if let Some(f) = self.sched_form.as_mut() {
            f.busy = true;
            f.error = None;
        }
        let api = self.api.clone();
        let tx = self.tx.clone();
        let edit_id = form.edit_id.clone();
        runtime().spawn(async move {
            let res = match &edit_id {
                Some(id) => api.patch(&format!("/api/schedules/{id}"), body).await,
                None => api.post("/api/schedules", body).await,
            };
            let r = match res {
                Ok(v) => match v.get("error").and_then(Value::as_str) {
                    Some(e) => Err(e.to_string()),
                    None => Ok(()),
                },
                Err(e) => Err(api_error_text(&e)),
            };
            if r.is_ok() {
                let l = api.list_schedules().await.map_err(|e| api_error_text(&e));
                let _ = tx.send(AppEvent::SchedulesLoaded(l)).await;
            }
            let _ = tx.send(AppEvent::ScheduleSaved(r)).await;
        });
        cx.notify();
    }

    pub(crate) fn render_schedule_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        use schedule::Repeat;
        let p = self.palette;
        let form = self.sched_form.clone()?;
        let editing = form.edit_id.is_some();
        let mut timing = form.timing.clone();
        timing.amount = self.schedule_interval_input.read(cx).value().trim().to_string();
        timing.time = self.schedule_time_input.read(cx).value().trim().to_string();
        let prompt = self.schedule_prompt_input.read(cx).value().trim().to_string();
        let gap = |d: Div| d.flex().flex_wrap().items_center().gap(px(8.));
        let word = |text: &'static str| div().text_size(px(13.)).text_color(p.ink).child(text);

        let what = page::text_area(&self.schedule_prompt_input, 96., &p, window, cx);
        let name = page::text_field(&self.schedule_title_input, &p, window, cx);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .child(page::labelled(&p, "What should zWork do?", what, Some(page::hint(&p, "Each run starts fresh, so say everything it needs to know."))))
            .child(page::labelled(&p, "Name", name, Some(page::hint(&p, "Leave empty and zWork picks one."))));

        if form.email {
            body = body.child(page::hint(&p, "This task runs when matching mail arrives. Only its text and switches can be changed here."));
        } else {
            let repeat = [
                (Repeat::Daily, "Every day", None),
                (Repeat::Weekdays, "Weekdays", None),
                (Repeat::Days, "Some days", None),
                (Repeat::Interval, "Every few hours", None),
            ];
            let mut when = div().flex().flex_col().items_start().gap(px(10.)).child(segmented("sched_repeat", &repeat, &timing.repeat, &p, cx, |this, v, _w, cx| {
                if let Some(f) = this.sched_form.as_mut() {
                    f.timing.repeat = v;
                }
                cx.notify();
            }));
            if timing.repeat == Repeat::Days {
                let mut days = gap(div());
                for (i, name) in schedule::DAY_NAMES.iter().enumerate() {
                    let on = timing.days[i];
                    let kind = if on { page::Kind::Primary } else { page::Kind::Secondary };
                    days = days.child(page::button(format!("sched_day_{i}"), *name, kind).small().pressed(on).on(&p, window, cx, move |this, _w, cx| {
                        if let Some(f) = this.sched_form.as_mut() {
                            f.timing.days[i] = !f.timing.days[i];
                        }
                        cx.notify();
                    }));
                }
                when = when.child(days);
            }
            let line = if timing.repeat == Repeat::Interval {
                gap(div())
                    .child(word("Every"))
                    .child(div().w(px(84.)).child(page::text_field(&self.schedule_interval_input, &p, window, cx)))
                    .child(segmented("sched_unit", &[(false, "minutes", None), (true, "hours", None)], &timing.hours, &p, cx, |this, v, _w, cx| {
                        if let Some(f) = this.sched_form.as_mut() {
                            f.timing.hours = v;
                        }
                        cx.notify();
                    }))
            } else {
                gap(div())
                    .child(word("At"))
                    .child(div().w(px(84.)).child(page::text_field(&self.schedule_time_input, &p, window, cx)))
                    .child(page::hint(&p, "24-hour clock, like 09:00 or 14:30"))
            };
            body = body.child(page::labelled(&p, "When", when.child(line), None));
        }

        let switch = |text: &'static str, on: bool, key: &'static str, cx: &mut Context<Root>, f: fn(&mut schedule::Form, bool)| {
            div().flex().items_center().justify_between().gap(px(12.)).w_full().pr(px(2.)).child(word(text)).child(widgets::toggle(key, on, &p, cx, move |this, v, _w, cx| {
                if let Some(form) = this.sched_form.as_mut() {
                    f(form, v);
                }
                cx.notify();
            }))
        };
        body = body.child(switch("Only tell me when something changed", form.only_changes, "sched_only_changes", cx, |f, v| f.only_changes = v));
        if editing {
            body = body.child(switch("On", form.enabled, "sched_enabled", cx, |f, v| f.enabled = v));
        }
        let wrong = form.error.clone().or_else(|| if form.email { None } else { schedule::trigger_fields(&timing, false).err() });
        body = body.child(match wrong {
            Some(e) => div().text_size(px(12.)).line_height(px(18.)).text_color(p.error_text()).child(e).into_any_element(),
            None => {
                let when = if form.email { "When matching mail arrives".to_string() } else { schedule::describe(&timing) };
                let result = if form.only_changes { "You hear from it in your Inbox only when something changed." } else { "Results go to your Inbox." };
                page::hint(&p, format!("{when}, while zWork is open and your computer is awake. {result}"))
            }
        });

        let d = page::Dialog {
            id: "schedule_form",
            title: if editing { "Edit task" } else { "New task" }.into(),
            width: 540.,
            // A click beside it would throw away what was typed.
            scrim_closes: prompt.is_empty(),
            close: page::act(|this, _, cx| this.close_schedule_form(cx)),
            field: Some(self.schedule_prompt_input.read(cx).focus_handle(cx)),
        };
        let save = if form.busy { "Saving…" } else if editing { "Save changes" } else { "Schedule it" };
        Some(self.dialog(d, body.pb(px(4.)), window, cx, |_, window, cx| {
            vec![
                page::button("sched_modal_cancel", "Cancel", page::Kind::Secondary).disabled(form.busy).on(&p, window, cx, |this, _w, cx| this.close_schedule_form(cx)),
                page::button("sched_modal_save", save, page::Kind::Primary)
                    .disabled(form.busy)
                    .on(&p, window, cx, |this, _w, cx| this.submit_schedule_form(cx)),
            ]
        }))
    }

    /// Closes the scheduled task dialog, unless it is busy saving.
    pub(crate) fn close_schedule_form(&mut self, cx: &mut Context<Self>) {
        if self.sched_form.as_ref().is_some_and(|f| !f.busy) {
            self.sched_form = None;
            cx.notify();
        }
    }

    pub(super) fn schedule_action(&self, path: String, method: &'static str, body: Option<Value>) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let res = match method {
                "POST" => api.post(&path, body.unwrap_or(json!({}))).await,
                "PATCH" => api.patch(&path, body.unwrap_or(json!({}))).await,
                "DELETE" => api.delete(&path).await,
                _ => Ok(Value::Null),
            };
            match res {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(Value::as_str) {
                        let _ = tx.send(AppEvent::Toast(err.to_string())).await;
                    }
                    let r = api.list_schedules().await.map_err(|e| api_error_text(&e));
                    let _ = tx.send(AppEvent::SchedulesLoaded(r)).await;
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Toast(api_error_text(&e))).await;
                }
            }
        });
    }

    fn run_task(&self, id: &str) {
        self.schedule_action(format!("/api/schedules/{id}/run"), "POST", Some(json!({})));
        RAN_AT.set(Some(Instant::now()));
    }

    /// While the page is open, keeps "next …" and "Last ran …" current (React reloads every
    /// minute), and picks up a run's result a few seconds after Run now, which ends "Started".
    pub(crate) fn scheduled_tick(&mut self, cx: &mut Context<Self>) {
        if self.view != View::Scheduled {
            POLLED_AT.set(None);
            return;
        }
        let ran = RAN_AT.get().is_some_and(|at| at.elapsed() > Duration::from_secs(6));
        // Opening the page loads it, so the first minute starts now.
        let stale = POLLED_AT.get().is_some_and(|at| at.elapsed() > Duration::from_secs(60));
        if POLLED_AT.get().is_none() {
            POLLED_AT.set(Some(Instant::now()));
        }
        if ran {
            RAN_AT.set(None);
        }
        if ran || stale {
            POLLED_AT.set(Some(Instant::now()));
            self.spawn_load_view(View::Scheduled, cx);
        }
    }

    /// Opens or closes a task's row; one is open at a time.
    pub(super) fn show_task(&self, id: &str, open: bool) {
        for t in self.schedules.get("tasks").and_then(Value::as_array).into_iter().flatten() {
            let other = s(t, "id");
            ui_set_expanded(&format!("sched_{other}"), open && other == id);
        }
    }

    fn task_menu(&self, t: &Value, title: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = s(t, "id");
        let mut menu = Vec::new();
        if !is_running(t) {
            let k = id.clone();
            menu.push(page::menu_item("Run now", IconName::Play, move |this, _, _| this.run_task(&k)));
        }
        let task = t.clone();
        menu.push(page::menu_item("Edit", IconName::Pencil, move |this, window, cx| this.open_schedule_form(Some(&task), window, cx)));
        let (k, name) = (id.clone(), title.to_string());
        menu.push(page::danger_item("Delete task…", IconName::Trash, move |this, _, cx| {
            let k = k.clone();
            let question = page::Confirm {
                title: format!("Delete {}?", page::quoted(&name)).into(),
                body: "It stops running. Results already in your Inbox stay.".into(),
                keep: "Keep task".into(),
                confirm: "Delete task".into(),
                action: page::act(move |this, _, _| this.schedule_action(format!("/api/schedules/{k}"), "DELETE", None)),
            };
            this.ask(question, cx);
        }));
        page::row_menu(format!("sched_more_{id}"), format!("More for {title}"), menu, &self.palette, window, cx)
    }

    /// The describe box's words open the dialog, where the day and time are picked.
    pub(crate) fn describe_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = self.sched_describe_input.read(cx).value().trim().to_string();
        if prompt.is_empty() {
            return;
        }
        self.sched_describe_input.update(cx, |st, cx| st.set_value("", window, cx));
        self.open_schedule_draft(json!({ "prompt": prompt }), false, window, cx);
    }

    /// Same shell as the chat's message box, so a prompt box looks the same everywhere.
    fn describe_box(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let focused = self.sched_describe_input.read(cx).focus_handle(cx).is_focused(window);
        let filled = !self.sched_describe_input.read(cx).value().trim().is_empty();
        let send = page::clickable("sched_describe_send", "Set up this task", &p, cx, |this, w, cx| this.describe_task(w, cx))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded_full()
            .bg(if filled { p.ink } else { alpha(p.ink, 0.07) })
            .when(!filled, |d| d.cursor_not_allowed())
            .child(widgets::icon(IconName::ArrowUp, if filled { p.paper } else { p.ink_faint }, 16.));
        div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .bg(p.paper)
            .border_1()
            .border_color(if focused { p.line_strong } else { p.line })
            .child(
                div()
                    .px(px(14.))
                    .pt(px(12.))
                    .child(gpui_kit::component::input::Input::new(&self.sched_describe_input).appearance(false).bordered(false).focus_bordered(false).aria_label("Describe a task").text_size(px(15.))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .px(px(10.))
                    .pb(px(10.))
                    .pt(px(4.))
                    .child(div().pl(px(10.)).truncate().text_size(px(12.)).text_color(p.ink_faint).child("You'll pick the day and time next"))
                    .child(gpui_kit::base::A11yDisabledExt::a11y_disabled(send, !filled)),
            )
            .into_any_element()
    }

    /// What an open task shows: its instructions, when it last ran, and what you can do.
    fn task_body(&self, t: &Value, now: chrono::DateTime<chrono::Local>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(t, "id");
        let running = is_running(t);
        let last = t.get("last_run_at").and_then(Value::as_i64).unwrap_or(0);
        let mut ran = if last > 0 { format!("Last ran {}", format_ago(last, now)) } else { "Hasn't run yet".to_string() };
        if running {
            ran.push_str(" · running now, the result will show up in your Inbox");
        }
        let (run, task) = (id.clone(), t.clone());
        let mut actions = div().flex().flex_wrap().gap(px(8.)).mt(px(12.));
        let chat = s(t, "last_chat_id");
        if !chat.is_empty() {
            actions = actions.child(page::button(format!("sched_result_{id}"), "See last result", page::Kind::Primary).icon(IconName::ArrowRight).on(&p, window, cx, move |this, window, cx| {
                clear_hover_state();
                this.open_chat(&chat, window, cx);
            }));
        }
        actions = actions
            .child(page::button(format!("sched_run_{id}"), "Run now", page::Kind::Secondary).icon(IconName::Play).disabled(running).on(&p, window, cx, move |this, _w, _cx| this.run_task(&run)))
            .child(page::button(format!("sched_edit_{id}"), "Edit", page::Kind::Secondary).icon(IconName::Pencil).on(&p, window, cx, move |this, window, cx| {
                this.open_schedule_form(Some(&task), window, cx)
            }));
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(div().max_w(px(620.)).text_size(px(13.)).line_height(px(21.)).text_color(p.ink_soft).child(s(t, "prompt")))
            .child(div().mt(px(8.)).text_size(px(12.)).text_color(p.ink_faint).child(ran))
            .child(actions)
            .into_any_element()
    }

    fn task_row(&self, t: &Value, now: chrono::DateTime<chrono::Local>, window: &mut Window, cx: &mut Context<Self>) -> page::Row {
        let p = self.palette;
        let id = s(t, "id");
        let title = pick_str(t, &["title"]).unwrap_or_else(|| "Scheduled task".into());
        let on = week::enabled(t);
        let how = schedule_summary(t);
        let meta = if !on {
            format!("Paused · {how}")
        } else if week::by_email(t) {
            how
        } else {
            format!("{how} · next {}", format_next(t.get("next_run_at").and_then(Value::as_i64).unwrap_or(0), now))
        };
        let crew = s(t, "crew_id");
        let face = self.crew_members.iter().find(|m| !crew.is_empty() && s(m, "id") == crew).map(|m| crate::ui::crew_face::crew_face(&s(m, "avatar"), &s(m, "color"), 34.).into_any_element());
        let icon = face.unwrap_or_else(|| {
            let repeats = t.get("interval_minutes").and_then(Value::as_u64).is_some_and(|m| m > 0);
            icon_tile(&p, if repeats { IconName::Repeat } else { IconName::CalendarDays }, Tone::Neutral, false)
        });
        let open = ui_expanded(&format!("sched_{id}"));
        let body = open.then(|| self.task_body(t, now, window, cx));
        let (k, run) = (id.clone(), id.clone());
        let switch = widgets::toggle(format!("sched_toggle_{id}"), on, &p, cx, move |this, on, _w, _cx| {
            this.schedule_action(format!("/api/schedules/{k}"), "PATCH", Some(json!({ "enabled": on })));
        });
        let menu = self.task_menu(t, &title, window, cx);
        let mut row = page::list_row(format!("sched_row_{id}"), title).second(meta).leading(icon).muted(!on).strong(on).body(body).body_inset(44.);
        if is_running(t) {
            row = row.trailing(status_badge(&p, "Started"));
        } else {
            row = row.hover_action(page::row_icon(format!("sched_play_{id}"), IconName::Play, "Run now", format!("sched_row_{id}"), &p, window, cx, move |this, _, _| this.run_task(&run)));
        }
        row.trailing(switch).trailing(menu).open(move |this, _, cx| {
            this.show_task(&id, !open);
            cx.notify();
        })
    }

    pub(crate) fn render_scheduled(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let now = chrono::Local::now();
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let on = tasks.iter().filter(|t| week::enabled(t)).count();
        let paused = tasks.len() - on;
        let filter = ui_sched_filter();
        let filters = on > 0 && paused > 0;
        let week_shown = week::week_shown();

        let mut bar = div().flex().flex_wrap().items_center().gap(px(8.)).child(self.week_switch(cx));
        if filters && !week_shown {
            let parts = [(0u8, "All", Some(tasks.len())), (1u8, "On", Some(on)), (2u8, "Paused", Some(paused))];
            bar = bar.child(segmented("sched_filter", &parts, &filter, &p, cx, |_this, v, _w, cx| {
                ui_set_sched_filter(v);
                cx.notify();
            }));
        }
        let mut content = div().flex().flex_col().w_full().child(bar.mb(px(16.))).child(self.describe_box(window, cx));
        let failed = tasks.is_empty() && self.schedules_failed;
        if failed {
            content = content.child(div().mt(px(32.)).child(page::error_note("sched_retry", "zWork couldn't load your scheduled tasks.", &p, window, cx, |this, _, cx| {
                this.spawn_load_view(View::Scheduled, cx)
            })));
        } else if !self.schedules_loaded {
            content = content.child(div().mt(px(32.)).child(page::loading_row("sched_loading", "Loading your tasks…", &p)));
        } else if week_shown {
            content = content.child(div().mt(px(32.)).child(self.render_week(None, window, cx)));
        } else {
            if !tasks.is_empty() {
                let shown = tasks.iter().filter(|t| !filters || filter == 0 || (filter == 1) == week::enabled(t));
                let rows = shown.map(|t| self.task_row(t, now, window, cx)).collect();
                // React says this on its "Open zWork when you log in" row, which isn't built here yet.
                let body = div().flex().flex_col().gap(px(8.)).child(page::list_group(rows, &p, window, cx)).child(page::hint(&p, "Tasks run while zWork is open and your computer is awake."));
                content = content.child(page::section(&p, "Your tasks", Some(tasks.len()), None, body).mt(px(32.)));
            }
            let ideas: Vec<_> = IDEAS.iter().filter(|idea| !tasks.iter().any(|t| s(t, "title") == idea.1)).collect();
            if !ideas.is_empty() {
                let rows = ideas
                    .into_iter()
                    .map(|&(icon, title, blurb, prompt, time, days)| {
                        let draft = json!({ "title": title, "prompt": prompt, "daily_time": time, "daily_weekdays": days });
                        let when = schedule_summary(&draft);
                        page::list_row(format!("sched_idea_{title}"), title)
                            .second(blurb)
                            .leading(icon_tile(&p, icon, Tone::Neutral, false))
                            .trailing(div().flex_none().text_size(px(11.5)).text_color(p.ink_faint).child(when))
                            .open(move |this, window, cx| this.open_schedule_draft(draft.clone(), false, window, cx))
                    })
                    .collect();
                let about = "Each one opens ready to edit, so you can change the wording or time first.";
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().mt(px(-6.)).text_size(px(12.5)).line_height(px(20.)).text_color(p.ink_muted).child(about))
                    .child(page::list_group(rows, &p, window, cx));
                content = content.child(page::section(&p, "Suggested", None, None, body).mt(px(32.)));
            }
        }
        let subtitle = if tasks.is_empty() {
            "Work zWork does on its own, on a schedule. What it finds lands in your Inbox.".to_string()
        } else if on == 0 {
            "Everything is paused.".to_string()
        } else {
            format!("{on} running on a schedule. What they find lands in your Inbox.")
        };
        page::page_shell("scheduled_scroll", "Scheduled", subtitle).body(self, content, window, cx)
    }
}

thread_local! {
    static RAN_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    static POLLED_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

fn is_running(t: &Value) -> bool {
    t.get("running").and_then(Value::as_bool).unwrap_or(false)
}

/// The "Started" pill from React's `Badge tone="info"`.
fn status_badge(p: &Palette, label: &'static str) -> AnyElement {
    div()
        .flex_none()
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(alpha(p.info, 0.3))
        .bg(alpha(p.info, 0.1))
        .text_size(px(10.5))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink)
        .flex()
        .items_center()
        .gap(px(4.))
        .child(div().size(px(6.)).rounded_full().bg(p.info))
        .child(label)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn says_when_in_words() {
        let at = |days: &[u64]| schedule_summary(&json!({ "daily_time": "09:00", "daily_weekdays": days }));
        let nine = crate::clock::clock_text("09:00");
        assert_eq!(at(&[]), format!("Every day at {nine}"));
        assert_eq!(at(&[5, 4, 3, 2, 1]), format!("Weekdays at {nine}"));
        assert_eq!(at(&[0, 6]), format!("Weekends at {nine}"));
        assert_eq!(at(&[1]), format!("Mondays at {nine}"));
        assert_eq!(at(&[3, 1]), format!("Mon, Wed at {nine}"));
        assert_eq!(schedule_summary(&json!({ "interval_minutes": 120 })), "Every 2 hours");
        assert_eq!(schedule_summary(&json!({ "interval_minutes": 150 })), "Every 2 h 30 min");
        assert_eq!(schedule_summary(&json!({ "trigger_type": "email", "email_from": "acme.com" })), "When an email from acme.com arrives");
    }

    #[test]
    fn says_when_it_runs_next_and_last_ran() {
        use chrono::TimeZone;
        let now = chrono::Local.with_ymd_and_hms(2026, 12, 21, 10, 0, 0).unwrap();
        let ms = |h: i64| now.timestamp_millis() + h * 60_000;
        assert_eq!(format_next(ms(0), now), "any moment now");
        assert_eq!(format_next(ms(12), now), "in 12 min");
        assert!(format_next(ms(24 * 60), now).starts_with("tomorrow at "));
        assert!(format_next(ms(3 * 24 * 60), now).starts_with("Thursday at "));
        assert_eq!(format_ago(ms(-5), now), "5 min ago");
        assert_eq!(format_ago(ms(-90), now), "an hour ago");
        assert_eq!(format_ago(ms(-24 * 60), now), "yesterday");
    }
}
