//! Motes page: zWork's take on ChatGPT's "Dots" — an iMessage-style chat with
//! a small always-on helper that has a name, a living visi face (the visi-react
//! avatar, rendered in an embedded transparent WebView2), a standing focus and
//! its own three-dot menu.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::Value;

use crate::app::Root;
use crate::model::Role;
use crate::theme::Palette;
use crate::ui::sidebar::rel_time;
use crate::ui::widgets;

const DEFAULT_LOOKS: &[(&str, &str)] = &[
    ("aurora", "Aurora"),
    ("ember", "Ember"),
    ("moss", "Moss"),
    ("tide", "Tide"),
    ("dusk", "Dusk"),
    ("rose", "Rose"),
    ("gold", "Gold"),
];

fn with_opacity(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

/// (start, end, glow) colours for a look id. The orb is a physical object, so
/// the same vivid gradient reads well on both light and dark backgrounds.
fn look_colors(look: &str, paused: bool) -> (Rgba, Rgba, Rgba) {
    if paused {
        return (rgb(0xf0f0f0), rgb(0x9c9ca4), rgb(0x9c9ca4));
    }
    match look {
        "ember" => (rgb(0xfff0d8), rgb(0xff8a4c), rgb(0xff8a4c)),
        "moss" => (rgb(0xe8faea), rgb(0x43b97f), rgb(0x43b97f)),
        "tide" => (rgb(0xe2f6ff), rgb(0x35a8ec), rgb(0x35a8ec)),
        "dusk" => (rgb(0xf2e7ff), rgb(0x9b6bff), rgb(0x9b6bff)),
        "rose" => (rgb(0xffe8f1), rgb(0xff6f9f), rgb(0xff6f9f)),
        "gold" => (rgb(0xfff4cf), rgb(0xf0b429), rgb(0xf0b429)),
        _ => (rgb(0xf4f6ff), rgb(0x6f8cff), rgb(0x6f8cff)),
    }
}

/// Hand-drawn mini visi face (gradient head + two glowing eyes). Used for the
/// sidebar nav icon, chat bubble avatars and look swatches so the whole app
/// shares one recognizable mote mark that matches the live visi face.
pub(crate) fn mote_face_glyph(look: &str, size: f32, paused: bool) -> AnyElement {
    let (a, b, _) = look_colors(look, paused);
    let eye_w = (size * 0.155).round().max(2.0);
    let eye_h = (size * 0.27).round().max(3.0);
    let gap = (size * 0.13).round().max(1.5);
    let eye = || {
        div()
            .flex_none()
            .w(px(eye_w))
            .h(px(eye_h))
            .rounded(px(eye_w * 0.5))
            .bg(with_opacity(rgb(0xffffff), 0.94))
    };
    let eyes = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(gap))
        .mt(px((size * 0.03).round()))
        .child(eye())
        .child(eye());
    let hl = div()
        .absolute()
        .top(px((size * 0.13).round()))
        .left(px((size * 0.2).round()))
        .size(px((size * 0.24).round()))
        .rounded_full()
        .bg(with_opacity(rgb(0xffffff), 0.32));
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(linear_gradient(
            145.0,
            linear_color_stop(a, 0.0),
            linear_color_stop(b, 1.0),
        ))
        .border_1()
        .border_color(with_opacity(rgb(0xffffff), 0.22))
        .when(paused, |d| d.opacity(0.7))
        .child(hl)
        .child(eyes)
        .into_any_element()
}

/// True when an assistant message is just one emoji (or a compound emoji with
/// skin-tone/ZWJ/variation selectors). Those render as a tapback reaction on
/// the user's message instead of a full reply bubble.
fn is_emoji_reaction(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 12 {
        return false;
    }
    let mut has_emoji = false;
    let mut others = 0usize;
    for c in t.chars() {
        let cp = c as u32;
        let modifier = cp == 0xFE0F
            || cp == 0xFE0E
            || cp == 0x20E3
            || cp == 0x200D
            || (0x1F3FB..=0x1F3FF).contains(&cp);
        let emoji = (0x1F000..=0x1FAFF).contains(&cp)
            || (0x2600..=0x27BF).contains(&cp)
            || (0x2B00..=0x2BFF).contains(&cp)
            || (0x2190..=0x21FF).contains(&cp);
        if emoji {
            has_emoji = true;
        } else if modifier || c.is_whitespace() {
            // allowed as part of a compound emoji
        } else {
            others += 1;
        }
    }
    has_emoji && others == 0
}

fn field_label(text: &str, p: &Palette) -> Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink_faint)
        .child(text.to_string())
}

fn mote_btn<F>(
    id: &'static str,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    primary: bool,
    disabled: bool,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    let label: SharedString = label.into();
    let (bg, fg, border) = if primary {
        (p.ink, p.paper, p.ink)
    } else {
        (p.paper, p.ink, p.line)
    };
    let hover_bg = if primary { p.ink_soft } else { p.paper.blend(p.overlay_hover) };
    let mut el = div()
        .id(id)
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(34.))
        .px(px(13.))
        .rounded(px(9.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .whitespace_nowrap();
    if let Some(ic) = icon {
        el = el.child(widgets::icon(ic, fg, 14.));
    }
    el = el.child(label);
    if disabled {
        el.opacity(0.45).into_any_element()
    } else {
        el.cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .active(move |s| s.opacity(0.9))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
            .into_any_element()
    }
}

/// Ghost square icon button used in the floating top-right chat controls.
fn ghost_icon_btn<F>(
    id: &'static str,
    icon: IconName,
    active: bool,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(px(8.))
        .when(active, |d| d.bg(p.overlay_hover))
        .cursor_pointer()
        .occlude()
        .hover(move |s| s.bg(p.overlay_hover))
        .active(move |s| s.opacity(0.8))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
        .child(widgets::icon(icon, if active { p.ink } else { p.ink_muted }, 17.))
        .into_any_element()
}

fn menu_row<F>(
    id: &'static str,
    icon: IconName,
    label: impl Into<SharedString>,
    danger: bool,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let p = *p;
    let label: SharedString = label.into();
    let fg = if danger { p.error } else { p.ink };
    let icon_fg = if danger { p.error } else { p.ink_muted };
    let hover = if danger {
        with_opacity(p.error, 0.10)
    } else {
        p.overlay_hover
    };
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(9.))
        .w_full()
        .h(px(34.))
        .px(px(10.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .text_color(fg)
        .cursor_pointer()
        .occlude()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)))
        .child(widgets::icon(icon, icon_fg, 14.))
        .child(div().flex_1().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child(label))
        .into_any_element()
}

impl Root {
    /// Window-level three-dot "Mote menu" (like a contact/iMessage menu):
    /// edit mote, pause/resume, message, delete.
    pub(crate) fn mote_menu_overlay(
        &self,
        pane_left: f32,
        seam: f32,
        pane_w: f32,
        p: &Palette,
        cx: &mut Context<Root>,
    ) -> AnyElement {
        let p = *p;
        let mote = self.current_mote().unwrap_or(Value::Null);
        let name = mote.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
        let look = mote.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
        let paused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
        let backdrop = div()
            .id("mote_menu_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                    this.mote_menu_open = false;
                    cx.notify();
                }),
            );
        let header = div()
            .id("mote_menu_header")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .px(px(8.))
            .py(px(8.))
            .rounded(px(10.))
            .cursor_pointer()
            .occlude()
            .hover(move |s| s.bg(p.overlay_hover))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_menu_open = false;
                this.mote_profile_open = true;
                cx.notify();
            }))
            .child(mote_face_glyph(&look, 32.0, paused))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(5.))
                                    .rounded_full()
                                    .bg(if paused { p.ink_faint } else { rgb(0x34c759) }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.ink_muted)
                                    .child(if paused { "Paused" } else { "Active" }),
                            ),
                    ),
            )
            .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 14.));
        // Dropdown anchored straight under the right-side ellipsis trigger:
        // controls are 3 × 32px + 2 × 2px gaps, right inset 14px, so the
        // ellipsis button's right edge sits 82px in from the pane's right edge.
        let (menu_bg, menu_border) = if p.is_dark {
            (rgb(0x242428), rgb(0x3a3a40))
        } else {
            (rgb(0xffffff), p.line)
        };
        let panel = div()
            .id("mote_menu_panel")
            .absolute()
            .left(px((pane_left + pane_w - 82.0 - 236.0).max(pane_left + 12.0)))
            .top(px(seam + 46.0))
            .w(px(236.))
            .flex()
            .flex_col()
            .p(px(6.))
            .rounded(px(14.))
            .border_1()
            .border_color(menu_border)
            .bg(menu_bg)
            .shadow_lg()
            .occlude()
            .with_animation(
                "mote_menu_in",
                Animation::new(Duration::from_millis(160)).with_easing(crate::ui::views::ease_smooth),
                |d: Stateful<Div>, t| d.opacity(t),
            )
            .child(header)
            .child(div().flex_none().w_full().h(px(1.)).bg(p.line_soft).my(px(4.)))
            .child(menu_row(
                "mote_menu_new_chat",
                IconName::SquarePen,
                "New chat",
                false,
                &p,
                cx,
                |this, window, cx| this.mote_new_chat(window, cx),
            ))
            .child(menu_row(
                "mote_menu_edit",
                IconName::SlidersHorizontal,
                "Edit mote",
                false,
                &p,
                cx,
                |this, _window, cx| {
                    this.mote_menu_open = false;
                    this.mote_profile_open = true;
                    cx.notify();
                },
            ))
            .child(menu_row(
                "mote_menu_pause",
                if paused { IconName::Play } else { IconName::Pause },
                if paused { "Resume mote".to_string() } else { "Pause mote".to_string() },
                false,
                &p,
                cx,
                |this, _window, cx| this.mote_toggle_pause(cx),
            ))
            .child(div().flex_none().w_full().h(px(1.)).bg(p.line_soft).my(px(4.)))
            .child(menu_row(
                "mote_menu_delete",
                IconName::Trash,
                "Delete mote",
                true,
                &p,
                cx,
                |this, _window, cx| this.mote_delete(cx),
            ));
        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .child(backdrop)
            .child(panel)
            .into_any_element()
    }

    /// Centered "Edit mote" sheet: profile header, name, look tiles, focus and activity.
    fn mote_profile_overlay(&self, p: &Palette, cx: &mut Context<Root>) -> AnyElement {
        let p = *p;
        let mote = self.current_mote().unwrap_or(Value::Null);
        let name = mote.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
        let look = mote.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
        let paused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
        let activity: Vec<Value> = mote
            .get("activity")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let backdrop = div()
            .id("mote_profile_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .bg(rgba(0x000000).opacity(0.46))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                    this.mote_profile_open = false;
                    cx.notify();
                }),
            );

        let close_x = div()
            .id("mote_profile_close")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.8))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_profile_open = false;
                cx.notify();
            }))
            .child(widgets::icon(IconName::X, p.ink_muted, 16.));

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(11.))
            .w_full()
            .px(px(20.))
            .py(px(15.))
            .border_b_1()
            .border_color(p.line_soft)
            .child(mote_face_glyph(&look, 38.0, paused))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(15.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child("Edit mote"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.ink_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(format!("{name} · {}", if paused { "Paused" } else { "Active" })),
                    ),
            )
            .child(close_x);

        let input_shell = |child: AnyElement| -> Div {
            div()
                .w_full()
                .flex()
                .items_center()
                .rounded(px(11.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .overflow_hidden()
                .child(child)
        };
        let name_shell = input_shell(
            Input::new(&self.mote_name_input)
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .cleanable(false)
                .h(px(38.))
                .into_any_element(),
        );
        let focus_shell = div()
            .w_full()
            .rounded(px(11.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .p(px(8.))
            .overflow_hidden()
            .child(
                Textarea::new(&self.mote_focus_input)
                    .appearance(false)
                    .bordered(false)
                    .w_full(),
            );

        let looks_list: Vec<(String, String)> = self
            .motes
            .get("looks")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|l| {
                        Some((
                            l.get("id").and_then(Value::as_str)?.to_string(),
                            l.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
                        ))
                    })
                    .collect()
            })
            .filter(|v: &Vec<(String, String)>| !v.is_empty())
            .unwrap_or_else(|| {
                DEFAULT_LOOKS
                    .iter()
                    .map(|(id, label)| (id.to_string(), label.to_string()))
                    .collect()
            });
        let mut swatches = div().flex().flex_row().flex_wrap().items_center().gap(px(8.)).w_full();
        for (lid, label) in looks_list {
            let selected = lid == look;
            let lid_click = lid.clone();
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("mote_look_{lid}")))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(5.))
                    .w(px(62.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if selected { p.ink } else { p.line })
                    .bg(if selected { p.overlay_selected } else { p.paper })
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.overlay_hover))
                    .active(move |s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.mote_set_look(&lid_click, cx);
                    }))
                    .child(mote_face_glyph(&lid, 28.0, false))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(if selected { p.ink } else { p.ink_muted })
                            .child(label),
                    ),
            );
        }

        let mut act_list = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden();
        if activity.is_empty() {
            act_list = act_list.child(
                div()
                    .px(px(12.))
                    .py(px(12.))
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .child("Nothing yet — send a message to get started."),
            );
        }
        for (i, a) in activity.iter().take(5).enumerate() {
            let title = a.get("title").and_then(Value::as_str).unwrap_or("Activity").to_string();
            let detail = a.get("detail").and_then(Value::as_str).unwrap_or("").to_string();
            let at = a.get("created_at").and_then(Value::as_i64).unwrap_or(0);
            act_list = act_list.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(9.))
                    .px(px(12.))
                    .py(px(9.))
                    .when(i > 0, |d| d.border_t_1().border_color(p.line_soft))
                    .child(div().mt(px(5.)).flex_none().size(px(6.)).rounded_full().bg(p.ink_faint))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(1.))
                            .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(title))
                            .when(!detail.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(17.))
                                        .text_color(p.ink_muted)
                                        .line_clamp(2)
                                        .child(detail),
                                )
                            }),
                    )
                    .when(at > 0, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(10.5))
                                .text_color(p.ink_faint)
                                .child(rel_time(at)),
                        )
                    }),
            );
        }

        let body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .px(px(20.))
            .py(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(field_label("NAME", &p))
                    .child(name_shell),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .w_full()
                    .child(field_label("LOOK", &p))
                    .child(swatches),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .w_full()
                    .child(field_label("FOCUS · STANDING INSTRUCTIONS", &p))
                    .child(focus_shell),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(5.))
                            .child(field_label("ACTIVITY", &p))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.ink_faint)
                                    .child(activity.len().to_string()),
                            ),
                    )
                    .child(act_list),
            );

        let save_btn = mote_btn(
            "mote_save",
            Some(IconName::Check),
            if self.mote_saving { "Saving…" } else { "Save changes" },
            true,
            self.mote_saving,
            &p,
            cx,
            |this, _window, cx| this.mote_save(cx),
        );
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .w_full()
            .px(px(20.))
            .py(px(13.))
            .border_t_1()
            .border_color(p.line_soft)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(11.))
                    .text_color(if self.mote_error.is_some() { p.error } else { p.ink_faint })
                    .child(
                        self.mote_error
                            .clone()
                            .unwrap_or_else(|| "Changes save to this device.".to_string()),
                    ),
            )
            .child(save_btn);

        let panel = div()
            .id("mote_profile_panel")
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(540.))
            .max_h(relative(0.86))
            .rounded(px(22.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .with_animation(
                "mote_profile_in",
                Animation::new(Duration::from_millis(180)).with_easing(crate::ui::views::ease_smooth),
                |d: Stateful<Div>, t| d.opacity(t),
            )
            .child(header)
            .child(
                div()
                    .id("mote_profile_scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(footer);

        div()
            .id("mote_profile_sheet")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(24.))
            .py(px(24.))
            .child(backdrop)
            .child(panel)
            .into_any_element()
    }

    pub(crate) fn render_motes(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mote = self.current_mote().unwrap_or(Value::Null);
        let name = mote.get("name").and_then(Value::as_str).unwrap_or("Mote").to_string();
        let look = mote.get("look").and_then(Value::as_str).unwrap_or("aurora").to_string();
        let focus = mote.get("instructions").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let paused = mote.get("paused").and_then(Value::as_bool).unwrap_or(false);
        let (_, _, glow) = look_colors(&look, paused);
        let menu_open = self.mote_menu_open;
        let profile_open = self.mote_profile_open;

        let chat_key = self
            .active_chat_id
            .as_deref()
            .map(|id| self.resolve_chat_key(id));
        let chat = chat_key.as_deref().and_then(|k| self.chats.get(k));
        let chat_loading = chat.is_some_and(|c| c.loading && c.messages.is_empty());
        let messages: Vec<(Role, String, bool, bool)> = chat
            .map(|c| {
                c.messages
                    .iter()
                    .filter(|m| m.role != Role::System)
                    .map(|m| {
                        let reveal_ready = m
                            .stream_started
                            .map(|t| t.elapsed().as_millis() as u64 >= crate::app::THINKING_REVEAL_MS)
                            .unwrap_or(true);
                        (m.role, m.text.clone(), reveal_ready, m.streaming)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_messages = !messages.is_empty();
        let streaming_here = self
            .streaming_key
            .as_deref()
            .map(|k| self.resolve_chat_key(k))
            == chat_key.clone()
            && chat_key.is_some();
        let imsg_blue = rgb(0x0a84ff);
        let is_dark = p.is_dark;
        let assistant_bg = if is_dark { rgb(0x222225) } else { rgb(0xffffff) };
        let pill_bg = if is_dark { rgb(0x2a2a2e) } else { rgb(0xffffff) };
        let pill_border = if is_dark { rgb(0x35353a) } else { p.line };

        // --- Conversation: full-bleed centered thread, no header bar ---
        let mut inner = div().w_full().max_w(px(700.)).flex().flex_col().gap(px(2.));
        if !has_messages {
            if chat_loading {
                inner = inner.items_center().justify_center().py(px(80.)).child(
                    div()
                        .text_size(px(13.))
                        .text_color(p.ink_muted)
                        .child("Loading conversation…"),
                );
            } else {
                let face = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(132.))
                    .rounded_full()
                    .bg(with_opacity(glow, 0.12))
                    .child(mote_face_glyph(&look, 104.0, paused));
                let greeting = format!("Hi, I'm {name}");
                let blurb = if paused {
                    format!("{name} is paused right now. Resume it from the menu to chat.")
                } else if focus.is_empty() {
                    "Tell me what you're working on, or pick a starter below.".to_string()
                } else {
                    focus.clone()
                };
                let mut chips = div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(8.))
                    .max_w(px(520.));
                for text in ["Plan my day", "Draft a reply", "Summarize something", "Help me focus"] {
                    let t = text.to_string();
                    chips = chips.child(
                        div()
                            .id(SharedString::from(format!("mote_chip_{text}")))
                            .rounded_full()
                            .border_1()
                            .border_color(p.line)
                            .bg(p.paper_raised)
                            .px(px(14.))
                            .py(px(8.))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if paused { p.ink_faint } else { p.ink_soft })
                            .cursor_pointer()
                            .when(!paused, |d| d.hover(move |s| s.bg(p.overlay_hover)))
                            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                                this.mote_send_quick(&t, window, cx);
                            }))
                            .child(text.to_string()),
                    );
                }
                inner = inner
                    .items_center()
                    .py(px(34.))
                    .child(face)
                    .child(
                        div()
                            .mt(px(14.))
                            .text_size(px(24.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .text_center()
                            .child(greeting),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .max_w(px(430.))
                            .text_size(px(13.5))
                            .line_height(px(21.))
                            .text_color(p.ink_muted)
                            .text_center()
                            .line_clamp(3)
                            .child(blurb),
                    )
                    .child(div().mt(px(16.)).child(chips));
            }
        } else {
            let now = chrono::Local::now();
            let stamp = format!("Today {}", now.format("%-I:%M %p"));
            inner = inner.child(
                div().w_full().flex().justify_center().pb(px(12.)).child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink_faint)
                        .child(stamp),
                ),
            );
            for (i, (role, text, reveal_ready, msg_streaming)) in messages.iter().enumerate() {
                let prev_role = if i > 0 { Some(messages[i - 1].0) } else { None };
                let gap_top = if i == 0 {
                    0.0
                } else if prev_role == Some(*role) {
                    4.0
                } else {
                    14.0
                };
                match role {
                    Role::User => {
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        // If the very next message is a finished emoji-only
                        // reply, show it as a tapback reaction on this bubble
                        // instead of a separate full reply.
                        let reaction: Option<String> = messages.get(i + 1).and_then(|(r, t, _, st)| {
                            if *r == Role::Assistant && !*st && is_emoji_reaction(t) {
                                Some(t.trim().to_string())
                            } else {
                                None
                            }
                        });
                        let mut wrap = div().relative().max_w(px(620.)).child(
                            div()
                                .max_w(px(620.))
                                .rounded(px(22.))
                                .bg(imsg_blue)
                                .px(px(16.))
                                .py(px(11.))
                                .text_size(px(15.))
                                .line_height(px(23.))
                                .text_color(rgb(0xffffff))
                                .whitespace_normal()
                                .child(trimmed.to_string()),
                        );
                        let has_reaction = reaction.is_some();
                        if let Some(emoji) = reaction {
                            // iMessage-style tapback: round badge overlapping the
                            // bubble's top-left corner.
                            wrap = wrap.child(
                                div()
                                    .absolute()
                                    .top(px(-13.))
                                    .left(px(-13.))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(p.line_soft)
                                    .bg(assistant_bg)
                                    .shadow_sm()
                                    .text_size(px(15.))
                                    .line_height(px(19.))
                                    .child(emoji),
                            );
                        }
                        let top_pad = if has_reaction { gap_top + 13.0 } else { gap_top };
                        inner = inner.child(
                            div().w_full().flex().justify_end().pt(px(top_pad)).child(wrap),
                        );
                    }
                    Role::Assistant => {
                        let trimmed = text.trim();
                        let is_last = i + 1 == messages.len();
                        // Already rendered as a reaction badge on the previous
                        // user bubble — don't also draw a reply bubble.
                        if *msg_streaming == false
                            && is_emoji_reaction(trimmed)
                            && prev_role == Some(Role::User)
                        {
                            continue;
                        }
                        // Wait a little before showing the typing dots so very
                        // fast replies never flash a "thinking" state.
                        let show_typing = trimmed.is_empty() && is_last && streaming_here && *reveal_ready;
                        if trimmed.is_empty() && !show_typing {
                            continue;
                        }
                        if show_typing {
                            // Compact three-dot bubble (not a full-width card).
                            let mut dots = div().flex().flex_row().items_center().gap(px(5.)).h(px(22.));
                            for di in 0..3 {
                                let delay = di as f32 * 0.18;
                                dots = dots.child(
                                    div()
                                        .flex_none()
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(p.ink_muted)
                                        .with_animation(
                                            SharedString::from(format!("mote_typing_dot_{di}")),
                                            Animation::new(Duration::from_millis(1200))
                                                .repeat_synced()
                                                .with_easing(|t| t),
                                            move |d: Div, t| {
                                                let phase = (t + delay) % 1.0;
                                                let b = (phase * std::f32::consts::PI).sin().abs();
                                                d.opacity(0.28 + 0.62 * b)
                                            },
                                        ),
                                );
                            }
                            let typing = div()
                                .flex()
                                .flex_none()
                                .flex_row()
                                .items_center()
                                .h(px(38.))
                                .px(px(15.))
                                .rounded(px(19.))
                                .border_1()
                                .border_color(p.line_soft)
                                .bg(assistant_bg)
                                .child(dots);
                            inner = inner.child(
                                div()
                                    .w_full()
                                    .flex()
                                    .justify_start()
                                    .pt(px(gap_top))
                                    .child(typing),
                            );
                        } else if trimmed.chars().count() <= 220 {
                            // Short plain replies hug their text (like an iMessage
                            // bubble) instead of stretching across the thread.
                            let bubble = div()
                                .max_w(px(620.))
                                .rounded(px(20.))
                                .border_1()
                                .border_color(p.line_soft)
                                .bg(assistant_bg)
                                .px(px(16.))
                                .py(px(10.))
                                .text_size(px(15.))
                                .line_height(px(23.))
                                .text_color(p.ink)
                                .whitespace_normal()
                                .child(trimmed.to_string());
                            inner = inner.child(
                                div()
                                    .w_full()
                                    .flex()
                                    .justify_start()
                                    .pt(px(gap_top))
                                    .child(bubble),
                            );
                        } else {
                            let prefix = format!("mote_md_{i}");
                            let card = div()
                                .w_full()
                                .rounded(px(18.))
                                .border_1()
                                .border_color(p.line_soft)
                                .bg(assistant_bg)
                                .px(px(18.))
                                .py(px(14.))
                                .child(crate::ui::markdown_view::render_markdown(
                                    trimmed,
                                    &p,
                                    &prefix,
                                    self.copied_key(),
                                    window,
                                    cx,
                                ));
                            inner = inner.child(div().w_full().pt(px(gap_top)).child(card));
                        }
                    }
                    Role::System => {}
                }
            }
        }

        let thread = div()
            .id("mote_thread_scroll")
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.mote_thread_scroll)
            .px(px(22.))
            .pt(px(58.))
            .pb(px(12.))
            .child(div().w_full().flex().justify_center().child(inner));

        // --- Floating chat chrome: centered profile chip + top-right controls ---
        let chip = div()
            .id("mote_profile_chip")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .border_1()
            .border_color(p.line_soft)
            .bg(p.paper)
            .px(px(7.))
            .py(px(4.))
            .shadow_sm()
            .cursor_pointer()
            .occlude()
            .hover(move |s| s.bg(p.paper_raised))
            .active(move |s| s.opacity(0.85))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_menu_open = false;
                this.mote_profile_open = true;
                cx.notify();
            }))
            .child(mote_face_glyph(&look, 24.0, paused))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .whitespace_nowrap()
                    .child(name.clone()),
            )
            .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 13.));
        let top_chip = div()
            .absolute()
            .top(px(10.))
            .left(px(0.))
            .right(px(0.))
            .flex()
            .justify_center()
            .child(chip);

        let top_controls = div()
            .absolute()
            .top(px(10.))
            .right(px(14.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .child(ghost_icon_btn(
                "mote_menu_btn",
                IconName::Ellipsis,
                menu_open,
                &p,
                cx,
                |this, _window, cx| {
                    this.mote_menu_open = !this.mote_menu_open;
                    cx.notify();
                },
            ))
            .child(ghost_icon_btn(
                "mote_pause_btn",
                if paused { IconName::Play } else { IconName::Pause },
                false,
                &p,
                cx,
                |this, _window, cx| this.mote_toggle_pause(cx),
            ))
            .child(ghost_icon_btn(
                "mote_edit_btn",
                IconName::SlidersHorizontal,
                profile_open,
                &p,
                cx,
                |this, _window, cx| {
                    this.mote_menu_open = false;
                    this.mote_profile_open = true;
                    cx.notify();
                },
            ));

        // --- Composer: one rounded pill with +, input, mic and blue send ---
        let has_text = !self.mote_message_input.read(cx).value().trim().is_empty();
        let can_send = has_text && !paused;
        let plus_btn = div()
            .id("mote_menu_plus")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded_full()
            .cursor_pointer()
            .when(menu_open, |d| d.bg(p.overlay_hover))
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.75))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.mote_menu_open = !this.mote_menu_open;
                cx.notify();
            }))
            .child(widgets::icon(IconName::Plus, p.ink_soft, 18.));
        let mic_btn = div()
            .id("mote_voice")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded_full()
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.75))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.toast("Voice for Motes is coming soon — use the main composer's mic for now.");
                cx.notify();
            }))
            .child(widgets::icon(IconName::Mic, p.ink_muted, 17.));
        let send_btn = div()
            .id("mote_send")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(34.))
            .rounded_full()
            .bg(imsg_blue)
            .opacity(if can_send { 1.0 } else { 0.55 })
            .cursor_pointer()
            .when(can_send, |d| {
                d.hover(move |s| s.opacity(0.88)).active(move |s| s.opacity(0.78))
            })
            .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                this.mote_send_message(window, cx);
            }))
            .child(widgets::icon(IconName::ArrowUp, rgb(0xffffff), 17.));
        let composer = div()
            .flex_none()
            .w_full()
            .flex()
            .justify_center()
            .px(px(20.))
            .pt(px(4.))
            .pb(px(16.))
            .bg(p.paper)
            .child(
                div()
                    .w_full()
                    .max_w(px(700.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.))
                    .h(px(50.))
                    .rounded(px(25.))
                    .border_1()
                    .border_color(pill_border)
                    .bg(pill_bg)
                    .pl(px(8.))
                    .pr(px(8.))
                    .when(paused, |d| d.opacity(0.78))
                    .child(plus_btn)
                    .child(
                        div().flex_1().min_w(px(0.)).child(
                            Input::new(&self.mote_message_input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .cleanable(false)
                                .h(px(36.)),
                        ),
                    )
                    .child(mic_btn)
                    .child(send_btn),
            );

        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(p.paper)
            .text_color(p.ink)
            .child(thread)
            .child(composer)
            .child(top_chip)
            .child(top_controls);
        if profile_open {
            root = root.child(self.mote_profile_overlay(&p, cx));
        }
        root.into_any_element()
    }
}
