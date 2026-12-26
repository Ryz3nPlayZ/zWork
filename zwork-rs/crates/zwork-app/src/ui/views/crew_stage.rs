//! The crew member editor: a stage over the whole window where the member stands in a light of
//! its own colour while you name it, brief it and choose its apps. Mirrors React's `CrewEditor`
//! (and `crew-stage*` in index.css). State lives in `crew` and `crew_extras`.

use gpui_kit::component::input::{Input, Textarea};

use super::crew::{close_editor, editor, editors, set_step};
use super::crew_extras::{cycle_look, look_now, title};
use super::*;
use crate::ui::crew_face::crew_face;
use crate::ui::motion;
use crate::ui::page::{self, Kind};

const PANEL_W: f32 = 420.;
const STEPS: [&str; 3] = ["Look", "Job", "Apps"];
const STARTERS: [(&str, &str); 3] = [
    ("Morning inbox", "Each morning, read my new email, flag anything that needs a reply today, and give me a short list with one line per message."),
    ("Weekly report", "Every Friday, pull this week's numbers from my sheets, compare them with last week, and write a one-page summary I can send to my team."),
    ("Research", "Find reliable sources on the topic I give you, compare what they say, and give me a short summary with links."),
];
/// React's light, member rise and step body: 700ms, 700ms, 180ms.
const DUR_LIGHT: Duration = Duration::from_millis(700);
const DUR_RISE: Duration = Duration::from_millis(700);

impl Root {
    pub(crate) fn render_crew_stage(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.view != View::Crew {
            return None;
        }
        let ed = editor()?;
        let (n, t) = editors()?;
        let p = self.palette;
        let (avatar, color, app_problem) = look_now();
        let name = n.read(cx).value().trim().to_string();
        let instructions = t.read(cx).value().trim().to_string();
        let shown = if name.is_empty() { "Your new member".to_string() } else { name.clone() };
        let can_next = if ed.step == 0 { !name.is_empty() } else { !instructions.is_empty() };
        let can_save = !name.is_empty() && !instructions.is_empty() && !app_problem && !ed.saving;
        let editing = ed.id.is_some();

        let vp = window.viewport_size();
        let (w, h) = (vp.width.as_f32(), vp.height.as_f32());
        let light_hex = super::crew::hex_color(&color).unwrap_or(p.line_strong);
        // Scoped per opening, so a new stage starts with its panel out and its light already in colour.
        let (open_t, light): (f32, Hsla) = window.with_id(SharedString::from(format!("crew_stage_{}", ed.opened)), |window| {
            (
                motion::tween_value("panel", if ed.arrived { 0. } else { 1. }, motion::snap(DUR_LIGHT), window, cx),
                motion::tween_value("light", Hsla::from(light_hex), motion::snap(DUR_LIGHT), window, cx),
            )
        });

        // The light: React masks a 90vmin square radially (solid to 15%, gone at the edge). GPUI has no
        // radial gradient, so a disc half that size casts a soft shadow of the colour instead.
        let r = 0.45 * w.min(h);
        let centre_x = (w - PANEL_W * open_t) / 2.;
        let glow = div()
            .absolute()
            .left(px(centre_x - r / 2.))
            .top(px(h / 2. - r / 2.))
            .size(px(r))
            .rounded_full()
            .shadow(vec![BoxShadow::new(px(0.), px(0.), Hsla { a: 0.4, ..light }).blur_radius(px(r / 2.))]);

        let size = (0.26 * w.min(h)).clamp(120., 220.);
        let arrow = |id: &'static str, label: &'static str, icon: IconName, delta: isize, cx: &mut Context<Self>| -> AnyElement {
            if ed.step != 0 || ed.arrived {
                return div().flex_none().size(px(40.)).into_any_element();
            }
            page::done(
                page::clickable(id, label, &p, cx, move |_this, _w, cx| {
                    cycle_look(delta);
                    cx.notify();
                })
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(40.))
                .rounded_full()
                .hover(move |s| s.bg(p.overlay_hover))
                .child(widgets::icon(icon, p.ink_muted, 20.)),
            )
        };
        let pop_id = SharedString::from(format!("crew_stage_pop_{}_{avatar}", ed.opened));
        let member = div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .id("crew_stage_face")
                    .role(Role::Image)
                    .aria_label(format!("{shown}, {} look", title(&avatar)))
                    .child(crew_face(&avatar, &color, size))
                    .with_animation(pop_id, Animation::new(Duration::from_millis(380)).with_easing(motion::ease_snap), |d, t| {
                        d.opacity(0.4 + 0.6 * (t / 0.6).min(1.))
                    }),
            )
            .child(
                div()
                    .mt(px(-8.))
                    .h(px(16.))
                    .w(px(size * 0.6))
                    .rounded_full()
                    .shadow(vec![BoxShadow::new(px(0.), px(0.), Hsla::from(p.ink).opacity(0.10)).blur_radius(px(12.)).spread_radius(px(-4.))]),
            );
        let member = rise(member, format!("crew_stage_rise_{}", ed.opened), 0);

        let line = if ed.arrived {
            "Pick them from the crew button in any chat or scheduled task.".to_string()
        } else if instructions.is_empty() {
            format!("{} look", title(&avatar))
        } else {
            instructions.clone()
        };
        let heading: AnyElement = if ed.arrived {
            div().text_size(px(30.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(format!("{shown} joined your crew")).into_any_element()
        } else {
            let focused = n.read(cx).focus_handle(cx).is_focused(window);
            div()
                .w_full()
                .border_b_1()
                .border_color(if focused { p.line_strong } else { motion::clear(p.line) })
                .when(!focused, |d| d.hover(move |s| s.border_color(p.line)))
                .child(Styled::h(
                    Styled::line_height(Input::new(&n), px(38.))
                        .text_size(px(30.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_center()
                        .aria_label("Name")
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .cleanable(false),
                    px(46.),
                ))
                .into_any_element()
        };
        let words = div()
            .mt(px(20.))
            .w_full()
            .max_w(px(448.))
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .occlude()
            .child(heading)
            .child(div().mt(px(4.)).max_w(px(384.)).min_h(px(20.)).line_clamp(2).text_size(px(13.)).line_height(px(20.)).text_color(p.ink_muted).child(line));
        let words = rise(words, format!("crew_stage_words_{}", ed.opened), 120);

        let stage = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .justify_center()
            .px(px(24.))
            .py(px(40.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(24.))
                    .child(arrow("crew_prev_look", "Previous look", IconName::ChevronLeft, -1, cx))
                    .child(member)
                    .child(arrow("crew_next_look", "Next look", IconName::ChevronRight, 1, cx)),
            )
            .child(words);

        let overlay = div()
            .id("crew_stage")
            .role(Role::Dialog)
            .aria_label(if editing { format!("Edit {name}") } else { "New crew member".into() })
            .absolute()
            .inset_0()
            .flex()
            .bg(p.paper)
            .text_color(p.ink)
            .overflow_hidden()
            .occlude()
            .child(
                // A click on the empty stage leaves the name field, so Left and Right change the look again.
                div()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| window.focus(&this.focus_handle, cx)))
                    .child(glow),
            )
            .child(stage)
            .when(open_t > 0.001, |d| d.child(self.render_crew_panel(&ed, open_t, &name, can_next, can_save, window, cx)))
            .child(
                // Below the window's own buttons where they sit top right.
                div().absolute().right(px(16.)).top(px(if crate::ui::TRAFFIC_LIGHTS { 16. } else { 48. })).child(page::icon_button(
                    "crew_stage_close",
                    IconName::X,
                    "Close",
                    &p,
                    window,
                    cx,
                    |_this, _w, cx| {
                        close_editor();
                        cx.notify();
                    },
                )),
            );
        Some(
            overlay
                .with_animation(SharedString::from(format!("crew_stage_in_{}", ed.opened)), Animation::new(Duration::from_millis(260)).with_easing(motion::ease_smooth), |d, t| d.opacity(t))
                .into_any_element(),
        )
    }

    /// The briefing panel on the right: steps, the step's body, and Back / Next / Save.
    #[allow(clippy::too_many_arguments)]
    fn render_crew_panel(&self, ed: &super::crew::Editor, open_t: f32, name: &str, can_next: bool, can_save: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some((_, t)) = editors() else { return div().into_any_element() };
        let editing = ed.id.is_some();
        let has_job = !t.read(cx).value().trim().is_empty();

        let mut pills = div().flex().gap(px(4.)).px(px(24.)).pt(px(56.));
        for (i, label) in STEPS.into_iter().enumerate() {
            let on = i == ed.step;
            let reachable = editing || i <= ed.step || (i == 1 && !name.is_empty()) || (i == 2 && !name.is_empty() && has_job);
            let look = |d: Stateful<Div>| {
                d.px(px(12.))
                    .py(px(4.))
                    .rounded_full()
                    .text_size(px(12.5))
                    .text_color(if on { p.ink } else { p.ink_muted })
                    .when(on, |d| d.bg(p.overlay_selected).font_weight(FontWeight::MEDIUM))
                    .child(label)
            };
            pills = pills.child(if reachable {
                let job = t.clone();
                page::done(look(page::clickable(SharedString::from(format!("crew_step_{i}")), label, &p, cx, move |_this, window, cx| {
                    set_step(i);
                    if i == 1 {
                        job.update(cx, |st, cx| st.focus(window, cx));
                    }
                    cx.notify();
                }))
                .when(!on, |d| d.hover(move |s| s.bg(p.overlay_hover))))
            } else {
                look(div().id(SharedString::from(format!("crew_step_{i}")))).opacity(0.4).into_any_element()
            });
        }

        let heading = |text: String| div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(text);
        let sub = |text: &'static str| div().mt(px(4.)).text_size(px(13.)).line_height(px(21.)).text_color(p.ink_muted).child(text);
        let mut body = div().id("crew_step_body").flex().flex_col().flex_1().min_h(px(0.)).overflow_y_scroll().px(px(24.)).pt(px(20.)).pb(px(16.));
        body = match ed.step {
            0 => body
                .child(heading("Who are they?".into()))
                .child(sub("Pick a look and a colour. You'll see them next to every chat they work on."))
                .child(self.render_look_step(cx)),
            1 => {
                let whose = if name.is_empty() { "their".to_string() } else { format!("{name}'s") };
                let mut chips = div().mt(px(8.)).flex().flex_wrap().gap(px(6.));
                for (i, (label, text)) in STARTERS.into_iter().enumerate() {
                    let job = t.clone();
                    chips = chips.child(page::done(
                        page::clickable(SharedString::from(format!("crew_starter_{i}")), label, &p, cx, move |_this, window, cx| {
                            job.update(cx, |st, cx| st.set_value(text, window, cx));
                            cx.notify();
                        })
                        .px(px(12.))
                        .py(px(6.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.line)
                        .text_size(px(12.5))
                        .text_color(p.ink_soft)
                        .hover(move |s| s.bg(p.overlay_hover))
                        .child(label),
                    ));
                }
                let focused = t.read(cx).focus_handle(cx).is_focused(window);
                body.child(heading(format!("What's {whose} job?")))
                    .child(sub("Say what to do, what you want back, and anything they should never do."))
                    .child(
                        div()
                            .mt(px(16.))
                            .w_full()
                            .px(px(4.))
                            .py(px(4.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(if focused { p.line_strong } else { p.line })
                            .bg(p.paper)
                            .text_size(px(14.))
                            .child(Textarea::new(&t).appearance(false).bordered(false).w_full()),
                    )
                    .child(div().mt(px(16.)).text_size(px(12.)).text_color(p.ink_muted).child("Or start from one of these"))
                    .child(chips)
            }
            _ => body
                .child(heading("What can they use?".into()))
                .child(sub("Apps you've connected in Connectors. Fewer apps means fewer surprises."))
                .child(self.render_apps_step(cx)),
        };
        if let Some(e) = ed.error.clone() {
            body = body.child(
                div().mt(px(16.)).px(px(12.)).py(px(8.)).rounded(px(8.)).border_1().border_color(p.error.opacity(0.25)).bg(p.error.opacity(0.10)).text_size(px(12.5)).text_color(p.error_text()).child(e),
            );
        }
        let body = motion::fade_in(body, SharedString::from(format!("crew_step_in_{}_{}", ed.opened, ed.step)));

        let saving = ed.saving;
        let step = ed.step;
        let back = if step > 0 {
            page::button("crew_back", "Back", Kind::Secondary).on(&p, window, cx, move |_this, _w, cx| {
                set_step(step - 1);
                cx.notify();
            })
        } else {
            page::button("crew_cancel", "Cancel", Kind::Secondary).on(&p, window, cx, |_this, _w, cx| {
                close_editor();
                cx.notify();
            })
        };
        let busy = |label: &str| if saving { "Saving…".to_string() } else { label.to_string() };
        let mut right = div().flex().gap(px(8.));
        if editing && step < 2 {
            right = right.child(page::button("crew_save", busy("Save"), Kind::Secondary).disabled(!can_save).on(&p, window, cx, |this, _w, cx| this.crew_save(cx)));
        }
        right = right.child(if step < 2 {
            let job = t.clone();
            page::button("crew_next", "Next", Kind::Primary).disabled(!can_next).on(&p, window, cx, move |_this, window, cx| {
                set_step(step + 1);
                if step == 0 {
                    job.update(cx, |st, cx| st.focus(window, cx));
                }
                cx.notify();
            })
        } else {
            let label = if editing { busy("Save changes") } else { busy(&format!("Add {}", if name.is_empty() { "member" } else { name })) };
            page::button("crew_add", label, Kind::Primary).disabled(!can_save).on(&p, window, cx, |this, _w, cx| this.crew_save(cx))
        });
        let footer = div().flex().items_center().justify_between().gap(px(8.)).px(px(24.)).py(px(16.)).border_t_1().border_color(p.line).child(back).child(right);

        // On arrival the panel folds its width away so the stage re-centres; the inside keeps 420px so nothing reflows.
        div()
            .flex_none()
            .h_full()
            .w(px(PANEL_W * open_t))
            .overflow_hidden()
            .border_l_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .opacity(open_t)
            .occlude()
            .child(div().flex().flex_col().w(px(PANEL_W)).h_full().child(pills).child(body).child(footer))
            .into_any_element()
    }
}

/// React's `crew-stage-rise`: up 28px into place while it fades in, over 700ms, `delay_ms` late.
/// shortcut: boxes can't scale or blur in GPUI, so the rise is opacity and position only.
fn rise(el: Div, id: String, delay_ms: u64) -> AnimationElement<Div> {
    let total = DUR_RISE.as_millis() as f32 + delay_ms as f32;
    el.relative().with_animation(SharedString::from(id), Animation::new(Duration::from_millis(total as u64)), move |d, t| {
        let e = motion::ease_smooth(((t * total - delay_ms as f32) / DUR_RISE.as_millis() as f32).clamp(0., 1.));
        d.opacity(e).top(px(28. * (1. - e)))
    })
}
