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
    if let Some(time) = t.get("daily_time").and_then(Value::as_str) {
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
}

impl Root {
    #[allow(dead_code)]
    fn refresh_schedules(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api.list_schedules().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::SchedulesLoaded(r)).await;
        });
    }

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
        self.schedule_prompt_input.update(cx, |st, cx| {
            st.set_value(prompt, window, cx);
            st.focus(window, cx);
        });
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
                    None => Ok(if edit_id.is_some() { "Changes saved".to_string() } else { "Scheduled".to_string() }),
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

    pub(crate) fn render_schedule_modal(
        &self,
        pane_left: f32,
        seam: f32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use schedule::Repeat;
        let p = self.palette;
        let Some(form) = self.sched_form.clone() else { return div().into_any_element() };
        let editing = form.edit_id.is_some();
        let mut timing = form.timing.clone();
        timing.amount = self.schedule_interval_input.read(cx).value().trim().to_string();
        timing.time = self.schedule_time_input.read(cx).value().trim().to_string();
        let can_save = !form.busy && !self.schedule_prompt_input.read(cx).value().trim().is_empty();
        let label = |text: &'static str| -> Div {
            div().text_size(px(12.5)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(text)
        };
        let shell = || {
            div().w_full().rounded(px(9.)).border_1().border_color(p.line).bg(p.paper).overflow_hidden()
        };

        let mut body = div().flex().flex_col().gap(px(14.)).w_full().px(px(20.)).pt(px(16.)).pb(px(4.));
        body = body
            .child(div().flex().flex_col().gap(px(7.)).child(label("Task name")).child(
                shell().h(px(38.)).flex().items_center().child(
                    gpui_kit::component::input::Input::new(&self.schedule_title_input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .cleanable(false)
                        .h(px(36.)),
                ),
            ))
            .child(
                div().flex().flex_col().gap(px(7.)).child(label("What should zWork do?")).child(
                    shell().child(
                        gpui_kit::component::input::Textarea::new(&self.schedule_prompt_input)
                            .appearance(false)
                            .bordered(false)
                            .h(px(96.)),
                    ),
                ).child(
                    div().text_size(px(11.5)).text_color(p.ink_faint).child("Each run starts fresh, so say everything it needs to know."),
                ),
            );

        if form.email {
            body = body.child(
                div().text_size(px(12.5)).text_color(p.ink_muted).child("This task runs when matching mail arrives. Only its text and switches can be changed here."),
            );
        } else {
            let mut when = div().flex().flex_col().gap(px(10.)).w_full().child(label("Repeat")).child(segmented(
                "sched_repeat",
                &[
                    (Repeat::Daily, "Every day", None),
                    (Repeat::Weekdays, "Weekdays", None),
                    (Repeat::Days, "Some days", None),
                    (Repeat::Interval, "Every few hours", None),
                ],
                &timing.repeat,
                &p,
                cx,
                |this, v, _w, cx| {
                    if let Some(f) = this.sched_form.as_mut() {
                        f.timing.repeat = v;
                    }
                    cx.notify();
                },
            ));
            if timing.repeat == Repeat::Days {
                let mut days = div().flex().flex_row().flex_wrap().gap(px(4.));
                for (i, name) in schedule::DAY_NAMES.iter().enumerate() {
                    let on = timing.days[i];
                    days = days.child(
                        div()
                            .id(SharedString::from(format!("sched_day_{i}")))
                            .px(px(10.))
                            .py(px(4.))
                            .rounded_full()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .when(on, |d| d.bg(p.ink).text_color(p.paper))
                            .when(!on, |d| d.text_color(p.ink_muted).hover(move |s| s.bg(p.overlay_hover).text_color(p.ink)))
                            .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                                if let Some(f) = this.sched_form.as_mut() {
                                    f.timing.days[i] = !f.timing.days[i];
                                }
                                cx.notify();
                            }))
                            .child(*name),
                    );
                }
                when = when.child(days);
            }
            let line = if timing.repeat == Repeat::Interval {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(13.)).text_color(p.ink).child("Every"))
                    .child(shell().w(px(84.)).h(px(36.)).child(
                        gpui_kit::component::input::Input::new(&self.schedule_interval_input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .cleanable(false)
                            .h(px(34.)),
                    ))
                    .child(segmented(
                        "sched_unit",
                        &[(false, "minutes", None), (true, "hours", None)],
                        &timing.hours,
                        &p,
                        cx,
                        |this, v, _w, cx| {
                            if let Some(f) = this.sched_form.as_mut() {
                                f.timing.hours = v;
                            }
                            cx.notify();
                        },
                    ))
            } else {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(13.)).text_color(p.ink).child("At"))
                    .child(shell().w(px(84.)).h(px(36.)).child(
                        gpui_kit::component::input::Input::new(&self.schedule_time_input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .cleanable(false)
                            .h(px(34.)),
                    ))
                    .child(div().text_size(px(11.5)).text_color(p.ink_faint).child("24-hour clock, like 09:00 or 14:30"))
            };
            body = body.child(when.child(line));
        }

        let switch_row = |text: &'static str, on: bool, key: &'static str, cx: &mut Context<Root>, f: fn(&mut schedule::Form, bool)| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .w_full()
                .child(div().text_size(px(13.)).text_color(p.ink).child(text))
                .child(widgets::toggle(key, on, &p, cx, move |this, v, _w, cx| {
                    if let Some(form) = this.sched_form.as_mut() {
                        f(form, v);
                    }
                    cx.notify();
                }))
        };
        body = body.child(switch_row("Only tell me when something changed", form.only_changes, "sched_only_changes", cx, |f, v| f.only_changes = v));
        if editing {
            body = body.child(switch_row(if form.enabled { "Runs on schedule" } else { "Paused" }, form.enabled, "sched_enabled", cx, |f, v| f.enabled = v));
        }
        let (hint, hint_color) = match (&form.error, schedule::trigger_fields(&timing, false)) {
            (Some(e), _) => (e.clone(), p.error),
            (None, Err(e)) if !form.email => (e, p.error),
            _ => {
                let when = if form.email { "When matching mail arrives".to_string() } else { schedule::describe(&timing) };
                (
                    format!("{when}, while zWork is open and your computer is awake. {}", if form.only_changes { "You hear from it in your Inbox only when something changed." } else { "Results go to your Inbox." }),
                    p.ink_faint,
                )
            }
        };
        body = body.child(div().text_size(px(11.5)).line_height(px(17.)).text_color(hint_color).whitespace_normal().child(hint));

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .px(px(20.))
            .pt(px(18.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .child(if editing { "Edit scheduled task" } else { "New scheduled task" }),
            );
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .w_full()
            .px(px(20.))
            .pt(px(14.))
            .pb(px(18.))
            .child(vbtn("sched_modal_cancel", None, "Cancel", VBtn::Secondary, form.busy, &p, cx, |this, _w, cx| {
                this.close_schedule_form(cx);
            }))
            .child(vbtn(
                "sched_modal_save",
                None,
                if form.busy { "Saving…" } else if editing { "Save changes" } else { "Schedule it" },
                VBtn::Primary,
                !can_save,
                &p,
                cx,
                |this, _w, cx| this.submit_schedule_form(cx),
            ));
        dialog_overlay("sched_modal", 540., pane_left, seam, header, body, footer, &p, cx, |this, cx| this.close_schedule_form(cx))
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

    fn schedule_row(&self, t: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = s(t, "id");
        let title = pick_str(t, &["title"]).unwrap_or_else(|| "Scheduled task".into());
        let prompt = pick_str(t, &["prompt"]).unwrap_or_default();
        let enabled = t.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let running = t.get("running").and_then(Value::as_bool).unwrap_or(false);
        let summary = schedule_summary(t);
        let next_run = t.get("next_run_at").and_then(Value::as_i64).unwrap_or(0);
        let last_run = t.get("last_run_at").and_then(Value::as_i64).unwrap_or(0);
        let last_chat = s(t, "last_chat_id");
        let is_interval = t.get("interval_minutes").and_then(Value::as_u64).is_some();
        let meta = if enabled {
            if running {
                format!("{summary} · running now")
            } else if next_run > 0 {
                format!("{summary} · next {}", future_time(next_run))
            } else {
                summary.clone()
            }
        } else {
            format!("Paused · {summary}")
        };
        let exp_key = format!("sched_{id}");
        let expanded = ui_expanded(&exp_key);
        let k_head = exp_key.clone();
        let k_toggle = id.clone();
        let k_run = id.clone();
        let k_quick = id.clone();
        let k_chat = last_chat.clone();
        let k_del = id.clone();
        let task_edit = t.clone();
        let edit_key = format!("sched_edit_{id}");
        let k_exp_render = exp_key.clone();
        let list_card_bg = p.paper_raised;
        let row_hover = p.paper_raised.blend(p.overlay_hover);

        hover_bg(format!("sched_row_{id}"), list_card_bg, row_hover, cx, move |el, cx| {
            let mut el = el.flex().flex_col().w_full();
            let head = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .w_full()
                .px(px(14.))
                .py(px(10.))
                .child(icon_tile(
                    &p,
                    if is_interval { IconName::Repeat } else { IconName::CalendarDays },
                    if running { Tone::Info } else { Tone::Neutral },
                    false,
                ))
                .child(
                    div()
                        .id(SharedString::from(format!("sched_head_{k_head}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .flex_1()
                        .min_w(px(0.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                            ui_toggle(&k_head);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(if enabled { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(if enabled { p.ink } else { p.ink_muted })
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.ink_muted)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(meta.clone()),
                                ),
                        )
                        .child(widgets::icon(
                            if expanded { IconName::ChevronDown } else { IconName::ChevronRight },
                            p.ink_faint,
                            14.,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .flex_none()
                        .child(row_icon_btn(edit_key, IconName::Pencil, &p, cx, move |this, window, cx| {
                            this.open_schedule_form(Some(&task_edit), window, cx);
                        }))
                        .when(running, |d| d.child(badge(&p, "Running", Tone::Info)))
                        .when(!running, |d| {
                            d.child(row_icon_btn(
                                format!("sched_quick_run_{k_quick}"),
                                IconName::Play,
                                &p,
                                cx,
                                move |this, _w, _cx| {
                                    this.schedule_action(
                                        format!("/api/schedules/{}/run", k_quick.clone()),
                                        "POST",
                                        Some(json!({})),
                                    );
                                },
                            ))
                        })
                        .child(widgets::toggle(
                            format!("sched_toggle_{k_toggle}"),
                            enabled,
                            &p,
                            cx,
                            move |this, on, _w, _cx| {
                                this.schedule_action(
                                    format!("/api/schedules/{}", k_toggle.clone()),
                                    "PATCH",
                                    Some(json!({ "enabled": on })),
                                );
                            },
                        )),
                );
            el = el.child(head);
            if expanded {
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .pl(px(58.))
                    .pr(px(14.))
                    .pb(px(14.));
                if !prompt.is_empty() {
                    body = body.child(
                        div()
                            .max_w(px(620.))
                            .text_size(px(13.))
                            .line_height(px(21.))
                            .text_color(p.ink_soft)
                            .whitespace_normal()
                            .child(prompt.clone()),
                    );
                }
                let run_line = if last_run > 0 {
                    format!("Last ran {}", rel_time(last_run))
                } else {
                    "Hasn't run yet".to_string()
                };
                let run_line = if running {
                    format!("{run_line} · running now, the result will show up in your Inbox")
                } else {
                    run_line
                };
                body = body.child(div().text_size(px(12.)).text_color(p.ink_faint).child(run_line));
                let mut actions = div().flex().flex_row().flex_wrap().items_center().gap(px(8.));
                if !k_chat.is_empty() {
                    let chat_id = k_chat.clone();
                    actions = actions.child(vbtn(
                        format!("sched_last_result_{id}"),
                        Some(IconName::ArrowRight),
                        "See last result",
                        VBtn::Primary,
                        false,
                        &p,
                        cx,
                        move |this, window, cx| {
                            clear_hover_state();
                            this.open_chat(&chat_id, window, cx);
                        },
                    ));
                }
                actions = actions.child(vbtn(
                    format!("sched_run_{k_run}"),
                    Some(IconName::Play),
                    "Run now",
                    VBtn::Secondary,
                    running,
                    &p,
                    cx,
                    move |this, _w, _cx| {
                        this.schedule_action(format!("/api/schedules/{}/run", k_run.clone()), "POST", Some(json!({})));
                    },
                ));
                let del_controls = confirm_delete_button(
                    format!("sched_del_{k_del}"),
                    format!("sched_del_confirm_{k_del}"),
                    "Delete",
                    &p,
                    cx,
                    move |this, _w, _cx| {
                        hover_reset(&format!("sched_row_{k_del}"));
                        this.schedule_action(format!("/api/schedules/{}", k_del.clone()), "DELETE", None);
                    },
                );
                actions = actions.children(del_controls);
                body = body.child(actions);
                el = el.child(fade_in(body, format!("sched_exp_{k_exp_render}"), 180, 4.0));
            }
            el
        })
    }

    pub(crate) fn render_scheduled(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let active_count = tasks
            .iter()
            .filter(|t| t.get("enabled").and_then(Value::as_bool).unwrap_or(true))
            .count();
        let paused_count = tasks.len().saturating_sub(active_count);

        let subtitle = if tasks.is_empty() {
            "Work zWork does on its own, on a schedule. What it finds lands in your Inbox.".to_string()
        } else if active_count == 0 {
            "Everything is paused. Turn a task on to let zWork run it again.".to_string()
        } else {
            format!("{active_count} running on a schedule. What they find lands in your Inbox.")
        };

        let filter = ui_sched_filter();
        let show_filter = tasks.len() >= 4 && active_count > 0 && paused_count > 0;
        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(self.week_switch(cx))
            .when(show_filter && !week::week_shown(), |d| {
                d.child(segmented(
                        "sched_filter",
                        &[
                            (0u8, "All", Some(tasks.len())),
                            (1u8, "On", Some(active_count)),
                            (2u8, "Paused", Some(paused_count)),
                        ],
                        &filter,
                        &p,
                        cx,
                        |_this, v, _w, cx| {
                            ui_set_sched_filter(v);
                            cx.notify();
                        },
                    ))
            });

        let new_btn = |key: &'static str, cx: &mut Context<Root>| -> AnyElement {
            vbtn(key, Some(IconName::Plus), "New task", VBtn::Primary, false, &p, cx, |this, window, cx| {
                this.open_schedule_form(None, window, cx);
            })
        };
        let actions = new_btn("schedule_new", cx);

        let mut content = div().flex().flex_col().w_full().gap(px(24.));

        if week::week_shown() {
            content = content.child(self.render_week(960., window, cx));
        } else if tasks.is_empty() {
            let empty = if self.schedules_loaded {
                self.empty_state(
                    IconName::CalendarClock,
                    "No scheduled tasks yet",
                    "Create a recurring task. Results land in your Inbox so you can approve what needs a decision.",
                    Some(new_btn("schedule_empty_new", cx)),
                )
            } else {
                self.empty_state(IconName::CalendarClock, "Loading scheduled tasks…", "Checking what runs on a schedule.", None)
            };
            content = content.child(empty);
        } else {
            let visible: Vec<&Value> = tasks
                .iter()
                .filter(|t| {
                    let enabled = t.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                    match filter {
                        1 if show_filter => enabled,
                        2 if show_filter => !enabled,
                        _ => true,
                    }
                })
                .collect();
            if visible.is_empty() {
                content = content.child(div().w_full().py(px(24.)).flex().justify_center().child(
                    div().text_size(px(13.)).text_color(p.ink_muted).child("No tasks match this filter."),
                ));
            } else {
                let rows: Vec<AnyElement> = visible.iter().map(|t| self.schedule_row(t, cx)).collect();
                content = content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .w_full()
                        .child(section_heading(&p, "Your tasks", Some(tasks.len()), Some("Click a task to see its instructions and actions.")))
                        .child(self.today_list_card(rows)),
                );
            }
        }

        self.page_shell_full(
            "scheduled_scroll",
            "Scheduled",
            &subtitle,
            Some(actions),
            Some(toolbar.into_any_element()),
            content.into_any_element(),
        )
    }
}
