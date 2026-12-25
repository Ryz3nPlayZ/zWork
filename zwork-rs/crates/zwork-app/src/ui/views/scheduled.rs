//! Scheduled tasks: the list, one task's row and the dialog to add or edit one.

use super::*;

pub(super) fn schedule_summary(t: &Value) -> String {
    if let Some(m) = t.get("interval_minutes").and_then(Value::as_u64) {
        if m >= 1440 && m % 1440 == 0 {
            let d = m / 1440;
            return if d == 1 { "Every day".into() } else { format!("Every {d} days") };
        }
        if m >= 60 && m % 60 == 0 {
            let h = m / 60;
            return if h == 1 { "Every hour".into() } else { format!("Every {h} hours") };
        }
        return format!("Every {m} minutes");
    }
    if let Some(time) = t.get("daily_time").and_then(Value::as_str).map(crate::clock::clock_text) {
        let days = t.get("daily_weekdays").and_then(Value::as_array).map(|a| a.len()).unwrap_or(7);
        if days >= 7 {
            return format!("Every day at {time}");
        }
        // Backend weekday numbers follow `num_days_from_sunday` (0 = Sunday).
        let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        let mut picked: Vec<usize> = t
            .get("daily_weekdays")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|d| d.as_u64()).map(|d| (d as usize) % 7).collect())
            .unwrap_or_default();
        picked.sort_by_key(|d| (d + 6) % 7);
        picked.dedup();
        if picked.is_empty() {
            return format!("{days} days a week at {time}");
        }
        let labels: Vec<&str> = picked.iter().map(|d| names[*d]).collect();
        return format!("{} at {time}", labels.join(", "));
    }
    if t.get("trigger_type").and_then(Value::as_str) == Some("email") {
        return "When matching mail arrives".into();
    }
    "Manual".into()
}

/// How often a task runs, without the time: "Every weekday", "Fridays", "Every 6 hours".
pub(super) fn how_often(t: &Value) -> String {
    let summary = schedule_summary(t);
    if s(t, "daily_time").is_empty() || t.get("interval_minutes").is_some_and(|m| !m.is_null()) {
        return summary;
    }
    let mut days: Vec<u64> = t.get("daily_weekdays").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).map(|d| d % 7).collect();
    days.sort_by_key(|d| (d + 6) % 7);
    days.dedup();
    let names = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];
    match days.as_slice() {
        [] | [_, _, _, _, _, _, _] => "Every day".into(),
        [1, 2, 3, 4, 5] => "Every weekday".into(),
        [6, 0] => "Weekends".into(),
        [d] => names[*d as usize].into(),
        _ => summary.split(" at ").next().unwrap_or_default().to_string(),
    }
}

impl Root {
    /// Opens the New / Edit scheduled task dialog; `task` None = a blank new one.
    pub fn open_schedule_form(&mut self, task: Option<&Value>, window: &mut Window, cx: &mut Context<Self>) {
        let t = task.cloned().unwrap_or_else(|| json!({}));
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

    /// What an open task shows: its instructions, what you can do, and when it last ran.
    fn task_body(&self, t: &Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(t, "id");
        let running = is_running(t);
        let last = t.get("last_run_at").and_then(Value::as_i64).unwrap_or(0);
        let ran = match (running, last) {
            (true, _) => "Running now. The result arrives in your Inbox.".to_string(),
            (_, 0) => "Hasn't run yet".to_string(),
            (_, ms) => format!("Last ran {}, {}", day_word(ms), time_of_ms(ms)),
        };
        let (run, task) = (id.clone(), t.clone());
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(
                page::button(format!("sched_run_{id}"), "Run now", page::Kind::Secondary)
                    .icon(IconName::Play)
                    .disabled(running)
                    .on(&p, window, cx, move |this, _w, _cx| this.run_task(&run)),
            )
            .child(page::button(format!("sched_edit_{id}"), "Edit", page::Kind::Secondary).on(&p, window, cx, move |this, window, cx| {
                this.open_schedule_form(Some(&task), window, cx)
            }));
        let chat = s(t, "last_chat_id");
        if !chat.is_empty() {
            actions = actions.child(page::button(format!("sched_result_{id}"), "See last result", page::Kind::Quiet).on(&p, window, cx, move |this, window, cx| {
                clear_hover_state();
                this.open_chat(&chat, window, cx);
            }));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            // Under the name; in a narrow window it needs the whole row.
            .when(!self.is_narrow(window), |d| d.pl(px(WHEN_W + 12.)))
            .child(div().max_w(px(620.)).text_size(px(13.)).line_height(px(20.)).text_color(p.ink).child(s(t, "prompt")))
            .child(actions.child(div().ml_auto().child(page::row_note(&p, ran))))
            .into_any_element()
    }

    fn task_row(&self, t: &Value, window: &mut Window, cx: &mut Context<Self>) -> page::Row {
        let p = self.palette;
        let id = s(t, "id");
        let title = pick_str(t, &["title"]).unwrap_or_else(|| "Scheduled task".into());
        let on = week::enabled(t);
        let next = t.get("next_run_at").and_then(Value::as_i64).unwrap_or(0);
        let (top, bottom) = if is_running(t) {
            ("Now".to_string(), "Running".to_string())
        } else if !on {
            (String::new(), "Not running".into())
        } else if week::by_email(t) {
            ("New email".into(), "Any time".into())
        } else if next > 0 {
            (time_of_ms(next), capital(&day_word(next)))
        } else {
            ("Soon".into(), String::new())
        };
        let mut how = how_often(t);
        if t.get("only_when_changed").and_then(Value::as_bool).unwrap_or(false) {
            how.push_str(", only when something changes");
        }
        let when = if top.is_empty() { div().flex_none().w(px(WHEN_W)).child(page::row_note(&p, bottom)).into_any_element() } else { page::time_col(&p, top, bottom, WHEN_W) };
        let open = ui_expanded(&format!("sched_{id}"));
        let body = open.then(|| self.task_body(t, window, cx));
        let (k, name) = (id.clone(), title.clone());
        let switch = widgets::toggle(format!("sched_toggle_{id}"), on, &p, cx, move |this, on, _w, _cx| {
            this.schedule_action(format!("/api/schedules/{k}"), "PATCH", Some(json!({ "enabled": on })));
        });
        let menu = self.task_menu(t, &name, window, cx);
        page::list_row(format!("sched_row_{id}"), title)
            .second(how)
            .leading(when)
            .strong(open)
            .trailing(switch)
            .trailing(menu)
            .body(body)
            .open(move |this, _, cx| {
                this.show_task(&id, !open);
                cx.notify();
            })
    }

    pub(crate) fn render_scheduled(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let (on, paused) = in_order(&tasks);
        let filter = ui_sched_filter();
        // Both parts are on screen, so choosing one only helps in a long list.
        let filters = tasks.len() > 5 && !on.is_empty() && !paused.is_empty();
        let show = |part: u8| !filters || filter == 0 || filter == part;
        let new = |id: &'static str, kind: page::Kind, window: &mut Window, cx: &mut Context<Self>| {
            page::button(id, "New task", kind).icon(IconName::Plus).on(&p, window, cx, |this, window, cx| this.open_schedule_form(None, window, cx))
        };

        let mut content = div().flex().flex_col().w_full().gap(px(32.));
        let mut bar = div().flex().flex_wrap().items_center().gap(px(8.)).child(self.week_switch(cx));
        if filters && !week::week_shown() {
            let parts = [(0u8, "All", Some(tasks.len())), (1u8, "On", Some(on.len())), (2u8, "Paused", Some(paused.len()))];
            bar = bar.child(segmented("sched_filter", &parts, &filter, &p, cx, |_this, v, _w, cx| {
                ui_set_sched_filter(v);
                cx.notify();
            }));
        }
        let failed = tasks.is_empty() && self.schedules_failed;
        if self.schedules_loaded && !failed {
            content = content.child(bar);
        }
        if failed {
            content = content.child(page::error_note("sched_retry", "zWork couldn't load your scheduled tasks.", &p, window, cx, |this, _, cx| {
                this.spawn_load_view(View::Scheduled, cx)
            }));
        } else if !self.schedules_loaded {
            content = content.child(page::loading_row("sched_loading", "Loading your tasks…", &p));
        } else if week::week_shown() {
            content = content.child(self.render_week(None, window, cx));
        } else if tasks.is_empty() {
            let new = new("schedule_empty_new", page::Kind::Secondary, window, cx);
            let why = "Give zWork a job to do at a set time, like a summary of the news every morning.";
            content = content.child(page::empty_state(&p, "Nothing scheduled", why, Some(new)));
        } else {
            let any_on = !on.is_empty();
            for (part, label, list) in [(1u8, "Coming up", on), (2u8, "Paused", paused)] {
                if list.is_empty() || !show(part) {
                    continue;
                }
                let rows = list.iter().map(|t| self.task_row(t, window, cx)).collect();
                let mut body = div().flex().flex_col().gap(px(8.)).child(page::list_group(rows, &p, window, cx));
                if part == 1 && any_on {
                    body = body.child(page::hint(&p, "Tasks run while zWork is open and your computer is awake."));
                }
                content = content.child(page::section(&p, label, Some(list.len()), None, body));
            }
        }
        let new = new("schedule_new", page::Kind::Primary, window, cx);
        page::page_shell("scheduled_scroll", "Scheduled", "Tasks zWork does on its own. Results arrive in your Inbox.").action(new).body(self, content, window, cx)
    }
}

/// Room for "Fri, Dec 25".
const WHEN_W: f32 = 76.;

fn is_running(t: &Value) -> bool {
    t.get("running").and_then(Value::as_bool).unwrap_or(false)
}

/// The tasks that are on, by what runs next (email tasks have no time, so they come last), and the paused ones.
fn in_order(tasks: &[Value]) -> (Vec<&Value>, Vec<&Value>) {
    let (mut on, paused): (Vec<&Value>, Vec<&Value>) = tasks.iter().partition(|t| week::enabled(t));
    on.sort_by_key(|t| if is_running(t) { 0 } else { t.get("next_run_at").and_then(Value::as_i64).filter(|_| !week::by_email(t)).unwrap_or(i64::MAX) });
    (on, paused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn says_how_often_in_words() {
        let on = |days: &[u64]| how_often(&json!({ "daily_time": "09:00", "daily_weekdays": days, "interval_minutes": null }));
        assert_eq!(on(&[]), "Every day");
        assert_eq!(on(&[0, 1, 2, 3, 4, 5, 6]), "Every day");
        assert_eq!(on(&[5, 4, 3, 2, 1]), "Every weekday");
        assert_eq!(on(&[0, 6]), "Weekends");
        assert_eq!(on(&[5]), "Fridays");
        assert_eq!(on(&[3, 1]), "Mon, Wed");
        assert_eq!(how_often(&json!({ "interval_minutes": 360 })), "Every 6 hours");
    }

    #[test]
    fn what_runs_next_comes_first() {
        let t = |id: &str, next: i64| json!({ "id": id, "next_run_at": next });
        let tasks = [t("late", 900), t("soon", 500), json!({ "id": "mail", "trigger_type": "email" }), json!({ "id": "off", "enabled": false }), json!({ "id": "now", "next_run_at": 950, "running": true })];
        let (on, paused) = in_order(&tasks);
        let ids = |l: &[&Value]| l.iter().map(|t| s(t, "id")).collect::<Vec<_>>();
        assert_eq!(ids(&on), ["now", "soon", "late", "mail"]);
        assert_eq!(ids(&paused), ["off"]);
    }
}
