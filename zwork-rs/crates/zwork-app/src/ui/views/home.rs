//! Home: what is next today, what needs you, and your widgets.

use super::*;

/// Header strip of a Home bento tile: 12.5px semibold title + optional muted
/// meta on a fixed 40px row.
fn today_tile_head(p: &Palette, title: &str, meta: Option<String>) -> Div {
    let mut head = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_none()
        .h(px(40.))
        .px(px(14.))
        .w_full()
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child(title.to_string()),
        );
    if let Some(meta) = meta.filter(|m| !m.is_empty()) {
        head = head.child(div().text_size(px(12.)).text_color(p.ink_soft).child(meta));
    }
    head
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

impl Root {
    /// Wide variant of the page shell for Home (upstream TodayPage: `max-w-[1180px]`,
    /// `px-6 pt-8 pb-16`, 22px semibold title + 13px ink-soft summary).
    #[allow(clippy::too_many_arguments)]
    fn pages_shell_wide(
        &self,
        scroll_id: &'static str,
        title: &str,
        subtitle: &str,
        actions: Option<AnyElement>,
        toolbar: Option<AnyElement>,
        content: AnyElement,
        max_w: f32,
    ) -> AnyElement {
        let p = self.palette;
        let mut header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap(px(12.))
            .w_full()
            .mb(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(title.to_string()),
                    )
                    .when(!subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(19.))
                                .text_color(p.ink_soft)
                                .child(subtitle.to_string()),
                        )
                    }),
            );
        if let Some(actions) = actions {
            header = header.child(div().flex().flex_row().items_center().gap(px(6.)).flex_none().child(actions));
        }
        let mut col = div()
            .w_full()
            .max_w(px(max_w))
            .flex()
            .flex_col()
            .px(px(24.))
            .pt(px(32.))
            .pb(px(64.))
            .child(header);
        if let Some(toolbar) = toolbar {
            col = col.child(div().w_full().mb(px(16.)).child(toolbar));
        }
        let col = col.child(content);
        div()
            .id(scroll_id)
            // Not a flex box: that would pin the page to the window's height and stop it scrolling.
            .flex_1()
            .min_h(px(0.))
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(fade_in(col, format!("page_in_{scroll_id}"), 180, 8.0)),
            )
            .into_any_element()
    }

    fn refresh_today(&self) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        runtime().spawn(async move {
            let r = api.list_today().await.map_err(|e| api_error_text(&e));
            let _ = tx.send(AppEvent::TodayLoaded(r)).await;
        });
    }

    /// Small quick-prompt chip on the ink lead card.
    fn pages_today_chip(&self, label: &'static str, prompt: &'static str, cx: &mut Context<Root>) -> AnyElement {
        let p = self.palette;
        let clear = alpha(p.paper, 0.0);
        let hover = alpha(p.paper, 0.10);
        let pressed = alpha(p.paper, 0.16);
        hover_bg(format!("today_chip_{label}"), clear, hover, cx, move |el, cx| {
            el.flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(10.))
                .rounded_full()
                .border_1()
                .border_color(alpha(p.paper, 0.20))
                .text_size(px(12.))
                .text_color(alpha(p.paper, 0.86))
                .cursor_pointer()
                .active(move |s| s.bg(pressed))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                    clear_hover_state();
                    this.ask_in_new_chat(prompt, window, cx);
                }))
                .child(widgets::icon(IconName::Sparkles, alpha(p.paper, 0.6), 12.))
                .child(label.to_string())
        })
    }

    /// One of the three counts on the ink lead card (TodayCard `Count`).
    fn today_count_box(
        &self,
        key: &str,
        value: String,
        label: &str,
        target: Option<View>,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        let p = self.palette;
        let base = alpha(p.paper, 0.0);
        let hover = alpha(p.paper, 0.10);
        let pressed = alpha(p.paper, 0.16);
        let label = label.to_string();
        hover_bg(format!("today_count_{key}"), base, hover, cx, move |el, cx| {
            let mut el = el
                .flex()
                .flex_col()
                .items_start()
                .justify_center()
                .gap(px(4.))
                .min_w(px(88.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .child(
                    div()
                        .text_size(px(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(28.))
                        .text_color(p.paper)
                        .child(value.clone()),
                )
                .child(div().text_size(px(12.)).line_height(px(16.)).text_color(alpha(p.paper, 0.8)).child(label));
            if let Some(target) = target {
                el = el
                    .cursor_pointer()
                    .active(move |s| s.bg(pressed))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                        clear_hover_state();
                        this.open_view(target, window, cx);
                    }));
            }
            el
        })
    }

    /// Compact bento tile with a title and one large number; opens `target`.
    fn today_count_tile(
        &self,
        key: &str,
        title: &str,
        value: String,
        label: &str,
        target: View,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        let p = self.palette;
        let base = p.paper_raised;
        let hover = p.paper_raised.blend(p.overlay_hover);
        let title = title.to_string();
        let label = label.to_string();
        hover_bg(format!("today_tile_{key}"), base, hover, cx, move |el, cx| {
            el.flex()
                .flex_col()
                .flex_1()
                .min_w(px(150.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.line)
                .hover(move |s| s.border_color(p.line_strong))
                .cursor_pointer()
                .active(move |s| s.opacity(0.94))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                    clear_hover_state();
                    this.open_view(target, window, cx);
                }))
                .child(today_tile_head(&p, &title, None))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .px(px(14.))
                        .pb(px(14.))
                        .child(
                            div()
                                .text_size(px(30.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_height(px(34.))
                                .text_color(p.ink)
                                .child(value.clone()),
                        )
                        .child(div().text_size(px(12.)).line_height(px(17.)).text_color(p.ink_soft).child(label)),
                )
        })
    }

    pub(crate) fn render_today(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let name = self
            .today
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.user.as_ref().and_then(|u| u.get("name").and_then(Value::as_str).map(str::to_string)))
            .unwrap_or_else(|| "there".into());
        let now_dt = chrono::Local::now();
        let hour = now_dt.format("%H").to_string().parse::<u32>().unwrap_or(9);
        let greeting = if hour < 5 {
            "Good evening"
        } else if hour < 12 {
            "Good morning"
        } else if hour < 18 {
            "Good afternoon"
        } else {
            "Good evening"
        };
        let date_line = now_dt.format("%A, %B %-d").to_string();
        let now_ms = self
            .today
            .get("now_ms")
            .and_then(Value::as_i64)
            .unwrap_or_else(|| now_dt.timestamp_millis());

        let meetings = self.today.get("meetings").and_then(Value::as_array).cloned().unwrap_or_default();
        let runs = self
            .today
            .get("overnight")
            .and_then(|o| o.get("runs"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // Mail parts of Home show only while Mail is on and Gmail is connected.
        let mail_connected = MAIL_VISIBLE && self.today.pointer("/mail/connected").and_then(Value::as_bool).unwrap_or(false);
        let waiting = if mail_connected {
            self.today.get("waiting").and_then(Value::as_array).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        let unread = self.today.get("inbox_unread").and_then(Value::as_u64).unwrap_or(0);
        let tasks = self.schedules.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
        let active_tasks = tasks
            .iter()
            .filter(|t| t.get("enabled").and_then(Value::as_bool).unwrap_or(true))
            .count();
        let needs_look = runs
            .iter()
            .filter(|r| r.get("status").and_then(Value::as_str).map(|v| v != "done").unwrap_or(false))
            .count();

        // Next meeting that is on now or still to come, plus how many are left today.
        let mut next_up: Option<(String, String, String, bool)> = None;
        for m in &meetings {
            let all_day = m.get("all_day").and_then(Value::as_bool).unwrap_or(false);
            if all_day {
                continue;
            }
            let start = pick_str(m, &["start"]).unwrap_or_default();
            let end = pick_str(m, &["end"]).unwrap_or_default();
            let (Some(sdt), Some(edt)) = (parse_meeting_dt(&start), parse_meeting_dt(&end)) else {
                continue;
            };
            let sm = sdt.timestamp_millis();
            let em = edt.timestamp_millis();
            let title = pick_str(m, &["title"]).unwrap_or_else(|| "Meeting".into());
            if sm <= now_ms && now_ms < em {
                next_up = Some((title, sdt.format("%H:%M").to_string(), edt.format("%H:%M").to_string(), true));
                break;
            }
            if sm > now_ms {
                next_up = Some((title, sdt.format("%H:%M").to_string(), edt.format("%H:%M").to_string(), false));
                break;
            }
        }
        let left_count = meetings
            .iter()
            .filter(|m| {
                if m.get("all_day").and_then(Value::as_bool).unwrap_or(false) {
                    return true;
                }
                let start = pick_str(m, &["start"]).unwrap_or_default();
                let end = pick_str(m, &["end"]).unwrap_or_default();
                match (parse_meeting_dt(&start), parse_meeting_dt(&end)) {
                    (_, Some(e)) => e.timestamp_millis() > now_ms,
                    (Some(st), None) => st.timestamp_millis() + 30 * 60_000 > now_ms,
                    _ => true,
                }
            })
            .count();

        // One-line summary: date, then the fact worth knowing first.
        let mut subtitle = format!("{date_line}.");
        if self.today_loaded {
            match &next_up {
                Some((title, _, _, true)) => subtitle.push_str(&format!(" {title} is on now.")),
                Some((title, time, _, false)) => subtitle.push_str(&format!(" Next up: {title} at {time}.")),
                None if !meetings.is_empty() => subtitle.push_str(" No more meetings today."),
                _ => {}
            }
            if needs_look == 1 {
                subtitle.push_str(" One overnight job needs a look.");
            } else if needs_look > 1 {
                subtitle.push_str(&format!(" {needs_look} overnight jobs need a look."));
            }
        }

        // Header actions: "Add to Home" (prefills a widget request in a new chat)
        // and a Refresh icon button.
        let actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .child(vbtn(
                "today_add_home",
                Some(IconName::Plus),
                "Add to Home",
                VBtn::Secondary,
                false,
                &p,
                cx,
                |this, window, cx| {
                    clear_hover_state();
                    this.composer
                        .update(cx, |state, cx| state.set_value("Make a widget for my Home page: ", window, cx));
                    this.new_chat(cx);
                    this.open_view(View::Chat, window, cx);
                },
            ))
            .child(square_icon_btn("today_refresh", IconName::RefreshCw, &p, cx, |this, _w, cx| {
                this.refresh_today();
                cx.notify();
            }))
            .into_any_element();

        // Lead card (ink): what's next, three counts, and the Ask box.
        let (kicker, big) = match &next_up {
            Some((_, _, e_clock, true)) => (format!("On now, until {e_clock}"), "Now".to_string()),
            Some((_, s_clock, _, false)) => ("Next up".to_string(), s_clock.clone()),
            None => ("Rest of today".to_string(), "Nothing scheduled".to_string()),
        };
        let mut lead_left = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(220.))
            .child(div().text_size(px(13.)).text_color(alpha(p.paper, 0.8)).child(kicker));
        if let Some((title, _, _, _)) = &next_up {
            lead_left = lead_left
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(38.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(42.))
                        .text_color(p.paper)
                        .child(big),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.paper)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(title.clone()),
                );
        } else {
            lead_left = lead_left
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(30.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(36.))
                        .text_color(p.paper)
                        .child(big),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(13.))
                        .text_color(alpha(p.paper, 0.8))
                        .child("Your calendar is clear."),
                );
        }
        let counts = div()
            .flex()
            .flex_row()
            .flex_none()
            .gap(px(4.))
            .child(self.today_count_box(
                "meetings",
                left_count.to_string(),
                if left_count == 1 { "meeting left" } else { "meetings left" },
                None,
                cx,
            ))
            .child(self.today_count_box(
                "jobs",
                active_tasks.to_string(),
                if active_tasks == 1 { "job today" } else { "jobs today" },
                Some(View::Scheduled),
                cx,
            ))
            .child(self.today_count_box("inbox", unread.to_string(), "in Inbox", Some(View::Inbox), cx));

        let ask = hover_bg("today_ask".into(), p.paper, p.paper.blend(p.overlay_hover), cx, move |el, cx| {
            el.flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .w_full()
                .rounded(px(12.))
                .p(px(4.))
                .pl(px(12.))
                .cursor_pointer()
                .active(move |s| s.opacity(0.94))
                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                    clear_hover_state();
                    this.new_chat(cx);
                    this.open_view(View::Chat, window, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(13.5))
                        .text_color(p.ink_muted)
                        .child("Ask zWork anything"),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .rounded(px(8.))
                        .bg(p.ink)
                        .child(widgets::icon(IconName::ArrowUp, p.paper, 16.)),
                )
        });
        let chips = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(self.pages_today_chip("Plan my day", "Plan my day around my meetings and tasks.", cx))
            .child(self.pages_today_chip("Catch me up", "Catch me up on what happened while I was away.", cx))
            .child(self.pages_today_chip("Check my inbox", "What is waiting for me in my inbox?", cx));
        let lead = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .p(px(16.))
            .rounded(px(16.))
            .bg(p.ink)
            .text_color(p.paper)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap(px(16.))
                    .w_full()
                    .child(lead_left)
                    .child(counts),
            )
            .child(ask)
            .child(chips);

        // Meetings tile.
        let mut meetings_tile = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(300.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .overflow_hidden()
            .child(today_tile_head(
                &p,
                "Meetings",
                if left_count > 0 { Some(format!("{left_count} to go")) } else { None },
            ));
        if meetings.is_empty() {
            meetings_tile = meetings_tile.child(today_empty_line(&p, "Nothing on your calendar today."));
        } else {
            let total = meetings.len();
            let mut rows = div()
                .flex()
                .flex_col()
                .w_full()
                .border_t_1()
                .border_color(p.line_soft);
            for (i, m) in meetings.iter().enumerate() {
                let title = pick_str(m, &["title", "summary", "subject"]).unwrap_or_else(|| "Meeting".into());
                let all_day = m.get("all_day").and_then(Value::as_bool).unwrap_or(false);
                let start = pick_str(m, &["start"]).unwrap_or_default();
                let end = pick_str(m, &["end"]).unwrap_or_default();
                let location = pick_str(m, &["location"]).unwrap_or_default();
                let attendees = m.get("attendees").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                let (when, is_now, past) = if all_day {
                    ("All day".to_string(), false, false)
                } else {
                    let st = parse_meeting_dt(&start);
                    let en = parse_meeting_dt(&end);
                    let s_clock = clock_of(&start);
                    let when = if s_clock.is_empty() {
                        pick_str(m, &["when", "time", "start_time"]).unwrap_or_else(|| "Today".into())
                    } else {
                        s_clock
                    };
                    let (now, past) = match (&st, &en) {
                        (Some(a), Some(b)) => (
                            a.timestamp_millis() <= now_ms && now_ms < b.timestamp_millis(),
                            b.timestamp_millis() <= now_ms,
                        ),
                        (Some(a), None) => (a.timestamp_millis() <= now_ms, false),
                        _ => (false, false),
                    };
                    (when, now, past)
                };
                let mut who: Vec<String> = Vec::new();
                if attendees > 0 {
                    who.push(format!("{attendees} {}", if attendees == 1 { "person" } else { "people" }));
                }
                if !location.is_empty() {
                    who.push(location.clone());
                }
                let sub = if who.is_empty() { "Just you".to_string() } else { who.join(", ") };
                let is_last = i + 1 == total;
                // "Prep me for this": a brief from mail and past notes, before it starts.
                let has_past = m.get("past_notes").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
                let prep = (!past && (mail_connected || has_past)).then(|| {
                    let busy = Root::today_prep_busy(&s(m, "id"));
                    let meeting = m.clone();
                    vbtn(
                        format!("today_prep_{i}"),
                        Some(IconName::Sparkles),
                        if busy { "Preparing…" } else { "Prep me for this" },
                        VBtn::Ghost,
                        busy,
                        &p,
                        cx,
                        move |this, _w, cx| this.today_prep(&meeting, cx),
                    )
                });
                let row = hover_bg(
                    format!("today_meeting_{i}"),
                    p.paper_raised,
                    p.paper_raised.blend(p.overlay_hover),
                    cx,
                    move |el, _cx| {
                        el.flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .py(px(8.))
                            .pl(px(14.))
                            .pr(px(14.))
                            .when(!is_last, |d| d.border_b_1().border_color(p.line_soft))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(56.))
                                    .text_size(px(12.))
                                    .text_color(if past { p.ink_soft } else { p.ink })
                                    .child(when.clone()),
                            )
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
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if past { p.ink_soft } else { p.ink })
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .child(title.clone()),
                                            )
                                            .when(is_now, |d| d.child(badge(&p, "Now", Tone::Success))),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.ink_soft)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(sub.clone()),
                                    ),
                            )
                            .children(prep)
                    },
                );
                rows = rows.child(row);
            }
            meetings_tile = meetings_tile.child(rows);
        }

        // Compact count tiles beside Meetings.
        let right_col = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(12.))
            .flex_1()
            .min_w(px(300.))
            .child(
                self.today_count_tile(
                    "inbox",
                    "Inbox",
                    unread.to_string(),
                    if unread == 0 {
                        "no unread messages from zWork"
                    } else if unread == 1 {
                        "unread message from zWork"
                    } else {
                        "unread messages from zWork"
                    },
                    View::Inbox,
                    cx,
                ),
            )
            .child(self.today_count_tile(
                "scheduled",
                "Scheduled",
                active_tasks.to_string(),
                match (tasks.is_empty(), active_tasks) {
                    (true, _) => "no recurring tasks yet",
                    (_, 1) => "task running on a schedule",
                    _ => "tasks running on a schedule",
                },
                View::Scheduled,
                cx,
            ));
        let bento = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(12.))
            .w_full()
            .child(fade_in_stagger(meetings_tile, "today_tile_meetings", 1, 10.0))
            .child(fade_in_stagger(right_col, "today_tile_counts", 2, 10.0));

        // Overnight tile.
        let overnight_label = self
            .today
            .get("overnight")
            .and_then(|o| o.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("Overnight")
            .to_string();
        let mut overnight_tile = div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .overflow_hidden()
            .child(today_tile_head(
                &p,
                &overnight_label,
                if runs.is_empty() { None } else { Some(runs.len().to_string()) },
            ));
        if runs.is_empty() {
            overnight_tile = overnight_tile
                .child(today_empty_line(&p, "No scheduled jobs ran. Jobs you schedule report here the next morning."));
        } else {
            let total = runs.len();
            let mut rows = div()
                .flex()
                .flex_col()
                .w_full()
                .border_t_1()
                .border_color(p.line_soft);
            for (i, r) in runs.iter().enumerate() {
                let task_id = pick_str(r, &["task_id", "id"]).unwrap_or_else(|| format!("run{i}"));
                let title = pick_str(r, &["title", "task_title", "label"]).unwrap_or_else(|| "Run".into());
                let status = pick_str(r, &["status", "state"]).unwrap_or_default();
                let headline = pick_str(r, &["headline"]).unwrap_or_default();
                let summary = pick_str(r, &["summary"]).unwrap_or_default();
                let ran_at = r.get("ran_at").and_then(Value::as_i64).unwrap_or(0);
                let (tone, status_label, icon) = match status.as_str() {
                    "done" => (Tone::Success, "Done", IconName::Check),
                    "needs_you" => (Tone::Warning, "Needs your OK", IconName::Moon),
                    "failed" => (Tone::Error, "Didn't finish", IconName::TriangleAlert),
                    _ => (Tone::Neutral, "Ran", IconName::Moon),
                };
                let exp_key = format!("run_{task_id}");
                let expanded = ui_expanded(&exp_key);
                let k1 = exp_key.clone();
                let k2 = exp_key.clone();
                let meta = if headline.is_empty() {
                    time_of_ms(ran_at)
                } else {
                    let clock = time_of_ms(ran_at);
                    if clock.is_empty() {
                        headline.clone()
                    } else {
                        format!("{clock}, {headline}")
                    }
                };
                let is_last = i + 1 == total;
                let row = hover_bg(
                    format!("today_run_{task_id}"),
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
                            .id(SharedString::from(format!("today_run_head_{k1}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .w_full()
                            .px(px(14.))
                            .py(px(10.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |_this, _ev: &ClickEvent, _w, cx| {
                                ui_toggle(&k1);
                                cx.notify();
                            }))
                            .child(icon_tile(&p, icon, tone, false))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.ink)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(title.clone()),
                                    )
                                    .when(!meta.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(p.ink_soft)
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(meta.clone()),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .flex_none()
                                    .child(badge(&p, status_label, tone))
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
                                .gap(px(10.))
                                .pl(px(58.))
                                .pr(px(14.))
                                .pb(px(14.));
                            if !summary.is_empty() {
                                body = body.child(
                                    div()
                                        .max_w(px(680.))
                                        .text_size(px(13.))
                                        .line_height(px(20.))
                                        .text_color(p.ink_soft)
                                        .whitespace_normal()
                                        .child(summary.clone()),
                                );
                            }
                            let primary = status == "needs_you";
                            body = body.child(div().flex().flex_row().flex_wrap().gap(px(8.)).child(vbtn(
                                format!("run_open_inbox_{task_id}"),
                                None,
                                "Open in Inbox",
                                if primary { VBtn::Primary } else { VBtn::Secondary },
                                false,
                                &p,
                                cx,
                                |this, window, cx| {
                                    clear_hover_state();
                                    this.open_view(View::Inbox, window, cx);
                                },
                            )));
                            el = el.child(fade_in(body, format!("run_exp_{k2}"), 180, 4.0));
                        }
                        el
                    },
                );
                rows = rows.child(row);
            }
            overnight_tile = overnight_tile.child(rows);
        }

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(fade_in_stagger(lead, "today_tile_lead", 0, 10.0))
            .child(bento)
            .child(fade_in_stagger(overnight_tile, "today_tile_overnight", 4, 10.0));

        // Waiting on you.
        if mail_connected {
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
            content = content.child(fade_in_stagger(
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
                    ),
                "today_tile_waiting",
                5,
                10.0,
            ));
        }

        content = content.child(self.render_home_week(window, cx));
        if let Some(w) = self.render_today_widgets(cx) {
            content = content.child(w);
        }

        self.pages_shell_wide(
            "today_scroll",
            &format!("{greeting}, {name}"),
            &subtitle,
            Some(actions),
            None,
            content.into_any_element(),
            1180.0,
        )
    }
}
