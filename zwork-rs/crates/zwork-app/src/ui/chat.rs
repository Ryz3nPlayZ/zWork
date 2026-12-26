//! Landing, conversation view, message rendering and composer.
//! Visual spec: Landing.tsx, ChatView.tsx, ChatInput.tsx, Message.tsx, ModelPicker.tsx,
//! TodoPanel.tsx (Parchment tokens, house easing curves).
//!
//! Motion implemented with GPUI animations (`with_animation`), matching the upstream
//! Tailwind keyframes:
//!   landing collapse 400ms cubic-bezier(0.22,1,0.36,1) · menu-in 260ms cubic-bezier(.32,.72,0,1)
//!   bubble-in 240ms cubic-bezier(0.22,1,0.36,1) · fold-in 300ms cubic-bezier(0.22,1,0.36,1)
//!   fade-in 180ms ease-out · press scale 0.97 over 120ms · typing caret blink 1s step-end
//!   shimmer 2.4s linear infinite · composer focus ring 180ms ease-out.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Scrollbar, ScrollbarMode};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::base::slider::{SliderIndicator, SliderThumb, SliderTrack};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{Root, Screen, SettingsTab, View, FORK_MERGE_MS, FORK_SPLIT_MS};
use crate::model::{
    attachment_size_label, PendingGate, PendingQuestion, Role, UiAttachment, UiChat, UiMessage,
    UiSubagent, UiTool,
};
use crate::slash::SlashKind;
use crate::theme::Palette;
use crate::ui::markdown_view::body_px;
use crate::ui::page::{act, ask_button, Confirm};
use crate::ui::artifact::{render_artifact_building, render_message_body, render_panel, InlineArtifactLayout};
use crate::ui::selectable_text::SelectableRichText;
use crate::ui::thinking_logo;
use crate::ui::voice_aura;
use crate::ui::widgets;

const ADD_TO_HOME_ASK: &str = "Add this to my Home as a widget.";

const EFFORTS: [(&str, &str); 5] = [
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra"),
    ("max", "Max"),
];

const WORKING_WORDS: [&str; 8] = [
    "Working…",
    "Thinking…",
    "Weaving…",
    "Shaping…",
    "Composing…",
    "Connecting…",
    "Solving…",
    "Searching…",
];

// ---------------------------------------------------------------------------
// Easing & color helpers
// ---------------------------------------------------------------------------

/// CSS `cubic-bezier(x1, y1, x2, y2)` as a GPUI easing function.
pub(crate) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 {
    let cx = move |u: f32| 3.0 * (1.0 - u) * (1.0 - u) * u * x1 + 3.0 * (1.0 - u) * u * u * x2 + u * u * u;
    let dx = move |u: f32| 3.0 * (1.0 - u) * (1.0 - u) * x1 + 6.0 * (1.0 - u) * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2);
    let cy = move |u: f32| 3.0 * (1.0 - u) * (1.0 - u) * u * y1 + 3.0 * (1.0 - u) * u * u * y2 + u * u * u;
    move |x: f32| {
        let x = x.clamp(0.0, 1.0);
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let mut u = x;
        for _ in 0..8 {
            let err = cx(u) - x;
            if err.abs() < 1e-4 {
                break;
            }
            let d = dx(u);
            if d.abs() < 1e-5 {
                break;
            }
            u = (u - err / d).clamp(0.0, 1.0);
        }
        if (cx(u) - x).abs() > 1e-3 {
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for _ in 0..16 {
                let mid = 0.5 * (lo + hi);
                if cx(mid) < x {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            u = 0.5 * (lo + hi);
        }
        cy(u)
    }
}

/// House curve `ease-smooth`: reveals, layout, panels.
pub(crate) fn ease_smooth() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.22, 1.0, 0.36, 1.0)
}

/// House curve `ease-snap`: menus, popovers.
pub(crate) fn ease_snap() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.32, 0.72, 0.0, 1.0)
}

/// CSS `ease-out`.
pub(crate) fn ease_out_soft() -> impl Fn(f32) -> f32 {
    cubic_bezier(0.0, 0.0, 0.2, 1.0)
}

/// Half the pane, so a page or diagram is readable, and the chat keeps the other half.
fn docked_panel_width(pane_w: f32) -> f32 {
    (pane_w * 0.5).clamp(400.0, 800.0).min((pane_w - 300.0).max(320.0))
}

pub(crate) fn with_alpha(c: Rgba, alpha: f32) -> Hsla {
    let mut h: Hsla = c.into();
    h.a = alpha.clamp(0.0, 1.0);
    h
}

/// Linear blend between two palette colors (returns an Hsla for styles).
pub(crate) fn mix(a: Rgba, b: Rgba, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let a: Hsla = a.into();
    let b: Hsla = b.into();
    Hsla {
        h: a.h + (b.h - a.h) * t,
        s: a.s + (b.s - a.s) * t,
        l: a.l + (b.l - a.l) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn mix_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    Hsla {
        h: a.h + (b.h - a.h) * t,
        s: a.s + (b.s - a.s) * t,
        l: a.l + (b.l - a.l) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Shadow color from the palette `shadow` token with an explicit strength.
fn shadow_alpha(p: &Palette, alpha: f32) -> Hsla {
    let mut c: Hsla = p.shadow.into();
    c.a = (alpha * if p.is_dark { 2.0 } else { 1.0 }).clamp(0.0, 1.0);
    c
}

fn soft_shadow(p: &Palette, y: f32, blur: f32, spread: f32, alpha: f32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), shadow_alpha(p, alpha))
        .blur_radius(px(blur))
        .spread_radius(px(spread))
}

/// Tailwind `shadow-pop`: 0 1px 2px shadow/0.05, 0 12px 32px shadow/0.10.
pub(crate) fn shadow_pop(p: &Palette) -> Vec<BoxShadow> {
    vec![
        soft_shadow(p, 1.0, 2.0, 0.0, 0.10),
        soft_shadow(p, 12.0, 32.0, -4.0, 0.24),
    ]
}

/// Tailwind `shadow-lift` (layered, downward weighted): menus, cards, composer focus.
fn shadow_lift(p: &Palette) -> Vec<BoxShadow> {
    vec![
        soft_shadow(p, 2.0, 4.0, -2.0, 0.14),
        soft_shadow(p, 8.0, 12.0, -6.0, 0.12),
        soft_shadow(p, 20.0, 28.0, -14.0, 0.12),
        soft_shadow(p, 36.0, 48.0, -28.0, 0.08),
    ]
}

/// Composer elevation: resting hairline-ring (0.5px) + soft pool; focused accent ring (1.5px).
/// `t` = 0 resting · 1 focused, so the ring can transition smoothly.
fn composer_ring(p: &Palette, t: f32) -> Vec<BoxShadow> {
    let spread = 0.5 + 1.0 * t;
    let ring_col = mix_hsla(with_alpha(p.ink, 0.10), with_alpha(p.accent, 0.45), t);
    let ring = BoxShadow::new(px(0.), px(0.), ring_col)
        .blur_radius(px(0.5 * t))
        .spread_radius(px(spread));
    let contact = soft_shadow(p, 1.0, 2.0, 0.0, 0.16 + 0.06 * t);
    let ambient = soft_shadow(p, 12.0, 28.0, -16.0, if p.is_dark { 0.40 } else { 0.26 });
    vec![ring, contact, ambient]
}

fn error_border(p: &Palette) -> Hsla {
    with_alpha(p.error, if p.is_dark { 0.5 } else { 0.32 })
}

fn error_bg(p: &Palette) -> Hsla {
    with_alpha(p.error, if p.is_dark { 0.12 } else { 0.07 })
}

/// Error copy color: the error token, nudged toward ink in light mode for contrast on the tint.
fn error_text(p: &Palette) -> Hsla {
    if p.is_dark {
        p.error.into()
    } else {
        mix(p.error, p.ink, 0.28)
    }
}

/// Shimmering grey status text: ink-faint → ink → ink-faint (2.4s linear loop).
fn shimmer_color(p: &Palette, t: f32) -> Hsla {
    let tri = 1.0 - (2.0 * t - 1.0).abs();
    mix(p.ink_faint, p.ink, tri * 0.72)
}

fn effort_label(effort: &str) -> &'static str {
    EFFORTS
        .iter()
        .find(|(id, _)| *id == effort)
        .map(|(_, label)| *label)
        .unwrap_or("Medium")
}

/// Stop left-clicks on a composer popover or its trigger from bubbling up to
/// the window root, where click-away dismissal lives.
fn swallow_mouse_down(_ev: &MouseDownEvent, _window: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// Effort text that softly fades/lifts in whenever it changes. The animation
/// id includes the text and a slot name, so GPUI starts a fresh tween only
/// when that particular label changes.
fn animated_effort_label(slot: &'static str, text: &'static str, color: impl Into<Hsla>) -> AnyElement {
    div()
        .flex_none()
        .text_color(color)
        .child(text)
        .with_animation(
            ElementId::Name(format!("thinking_label:{}:{}", slot, text).into()),
            Animation::new(Duration::from_millis(260)).with_easing(ease_smooth()),
            |d, t| d.opacity(t).relative().top(px(4.0 * (1.0 - t))),
        )
        .into_any_element()
}

/// Per-level accent colour and one-line description, in the spirit of Claude
/// Code's colour-coded effort slider and T3 Code's spectrum reasoning slider.
fn effort_meta(effort: &str) -> (Rgba, &'static str) {
    match effort {
        "low" => (rgba(0x3fb89bff), "Quick answers to simple questions."),
        "medium" => (rgba(0x5b9cf0ff), "Balanced speed and care for everyday work."),
        "high" => (rgba(0x8f6bf2ff), "More time on harder tasks."),
        "xhigh" => (rgba(0xe15f8aff), "Deep thinking for tricky, many-step work."),
        _ => (
            rgba(0xf08a3cff),
            "Ultra: the deepest thinking. Uses your allowance faster.",
        ),
    }
}

/// Accent for the "Ultra" state (maximum reasoning effort): a soft violet that
/// stays legible in both themes.
fn ultra_purple(p: &Palette) -> Rgba {
    if p.is_dark {
        rgba(0xa78bfaff)
    } else {
        rgba(0x7357e8ff)
    }
}

/// Human-readable provider name for a credential id, used as a group heading
/// in the model picker / connect modal.
fn credential_label(cred: &str) -> String {
    match cred {
        "opencode-go" | "opencode" => "OpenCode Go".into(),
        "anthropic" | "direct_claude" | "claude_code" => "Claude".into(),
        "openai" | "direct_codex" | "chatgpt_plan" => "OpenAI".into(),
        "openrouter" => "OpenRouter".into(),
        "google" | "gemini" => "Google".into(),
        "deepseek" => "DeepSeek".into(),
        "xai" => "xAI".into(),
        "groq" => "Groq".into(),
        "mistral" => "Mistral".into(),
        "" => "Other".into(),
        other => other
            .split(|c| c == '-' || c == '_' || c == ':')
            .filter(|s| !s.is_empty())
            .map(|w| {
                let mut ch = w.chars();
                match ch.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + ch.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn tool_icon(tool: &UiTool) -> IconName {
    // The tool's own name decides; the label is free text ("Wrote packing-list.md"
    // matched "list" and drew a search icon), so it only helps an unknown tool.
    tool_kind_icon(&tool.name.to_lowercase())
        .or_else(|| tool_kind_icon(&tool.label.to_lowercase()))
        .unwrap_or(IconName::Wrench)
}

fn tool_kind_icon(n: &str) -> Option<IconName> {
    Some(if n.contains("todo") || n.contains("plan") {
        // Before write/update: the to-do tool is update_todos (or todo_write).
        IconName::ListTodo
    } else if n.contains("bash") || n.contains("shell") || n.contains("terminal") || n.contains("exec") || n.contains("command") {
        IconName::Terminal
    } else if n.contains("write") || n.contains("edit") || n.contains("create") || n.contains("patch") || n.contains("update") {
        IconName::Pencil
    } else if n.contains("delete") || n.contains("remove") {
        IconName::Trash
    } else if n.contains("read") || n.contains("file") || n.contains("open") || n.contains("doc") {
        IconName::FileText
    } else if n.contains("search") || n.contains("find") || n.contains("grep") || n.contains("glob") || n.contains("list") {
        IconName::Search
    } else if n.contains("browser") || n.contains("web") || n.contains("fetch") || n.contains("http") || n.contains("url") {
        IconName::Globe
    } else if n.contains("folder") || n.contains("dir") {
        IconName::Folder
    } else {
        return None;
    })
}

#[cfg(test)]
mod tool_icon_tests {
    use super::*;
    use core::prelude::v1::test;

    fn icon(name: &str, label: &str) -> IconName {
        tool_icon(&UiTool { name: name.into(), label: label.into(), ..Default::default() })
    }

    #[test]
    fn the_tool_name_picks_the_icon() {
        assert_eq!(icon("write", "Wrote packing-list.md"), IconName::Pencil);
        assert_eq!(icon("read", "Read the guest list"), IconName::FileText);
        assert_eq!(icon("web_search", "Searched for venues"), IconName::Search);
        assert_eq!(icon("mystery", "Edited notes"), IconName::Pencil);
        assert_eq!(icon("mystery", "Did a thing"), IconName::Wrench);
        assert_eq!(icon("update_todos", "Updated the plan"), IconName::ListTodo);
    }
}

/// 32px icon button that scales to 0.97 while held (120ms), matching `.press:active`.
/// The animation element only mounts while the button is held, so releasing snaps
/// back to full size without replaying an animation on first render.
fn pressable_circle<E: Styled + IntoElement + 'static>(_anim_id: impl Into<SharedString>, _pressed: bool, base: f32, el: E) -> AnyElement {
    // Keep the element tree identical while pressed: toggling an animation
    // wrapper between mouse-down and mouse-up changes the button's element-id
    // path, which drops GPUI's pending click (the send arrow never fired).
    // The press feedback comes from the button's own `.active()` style instead.
    el.size(px(base)).into_any_element()
}

/// Small fixed-color icon wrapper (a `Div`, so it can carry style animations).
fn icon_box(name: IconName, color: Rgba, size: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .text_size(px(size))
        .text_color(color)
        .child(name)
}

/// A Lucide `ChevronDown` SVG rotated by `angle` radians (for 180° open/close rotation).
pub(crate) fn chevron_svg(color: Rgba, size: f32, angle: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .child(
            svg()
                .path(IconName::ChevronDown.path())
                .size(px(size))
                .text_color(color)
                .with_transformation(Transformation::rotate(radians(angle))),
        )
}

/// Chevron that rotates 180° over 200ms ease-smooth when `expanded` flips. Uses keyed
/// state (`base::transition`), so the first render adopts the current angle (no boot spin)
/// and later open/close toggles animate both directions.
fn rotating_chevron(anim_id: SharedString, expanded: bool, color: Rgba, size: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    let target = if expanded { std::f32::consts::PI } else { 0.0 };
    let policy = gpui_kit::base::Transition::new(Duration::from_millis(200)).ease(ease_smooth());
    let angle: f32 = gpui_kit::base::transition(
        ElementId::Name(SharedString::from(format!("chat.chev:{anim_id}"))),
        target,
        policy,
        window,
        cx,
    );
    chevron_svg(color, size, angle).into_any_element()
}

fn fixed_box(size: f32, child: AnyElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .child(child)
}

// ---------------------------------------------------------------------------
// Composer menu hover / press motion (keyed state, house 140ms / 120ms curves)
// ---------------------------------------------------------------------------

/// Per-element hover + press state stored in the window's keyed state so menu
/// rows and triggers animate colour over 140ms and dip on press over 120ms.
#[derive(Clone)]
struct RowFeel {
    scope: ElementId,
    hovered: Entity<bool>,
    pressed: Entity<bool>,
}

#[derive(Clone, Copy)]
struct RowFx {
    hovered: bool,
    hover: f32,
    press: f32,
}

impl RowFeel {
    fn new(name: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let scope = ElementId::NamedChild(Arc::new(ElementId::Name("chat.feel".into())), name.into());
        window.with_id(scope.clone(), |window| {
            let hovered = window.use_keyed_state("chat.feel.hovered", cx, |_, _| false);
            let pressed = window.use_keyed_state("chat.feel.pressed", cx, |_, _| false);
            Self { scope, hovered, pressed }
        })
    }

    fn sample(&self, window: &mut Window, cx: &mut App) -> RowFx {
        let hovered = *self.hovered.read(cx);
        let pressed = *self.pressed.read(cx);
        let (hover, press) = window.with_id(self.scope.clone(), |window| {
            let hover: f32 = gpui_kit::base::transition(
                "chat.hover",
                if hovered { 1.0_f32 } else { 0.0 },
                gpui_kit::base::Transition::new(Duration::from_millis(140)).ease(ease_smooth()),
                window,
                cx,
            );
            let press: f32 = gpui_kit::base::transition(
                "chat.press",
                if pressed { 1.0_f32 } else { 0.0 },
                gpui_kit::base::Transition::new(Duration::from_millis(120)).ease(ease_out_soft()),
                window,
                cx,
            );
            (hover, press)
        });
        RowFx { hovered, hover, press }
    }

    fn on_hover(&self) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        self.on_hover_with(|_, _, _| {})
    }

    /// [`RowFeel::on_hover`] that also tells a menu's sliding highlight (one hover listener each).
    fn on_hover_with(&self, extra: impl Fn(bool, &mut Window, &mut App) + 'static) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let hovered = self.hovered.clone();
        let pressed = self.pressed.clone();
        move |is_hovered: &bool, window: &mut Window, cx: &mut App| {
            extra(*is_hovered, window, cx);
            let h = *is_hovered;
            if *hovered.read(cx) != h {
                hovered.update(cx, |v, cx| {
                    *v = h;
                    cx.notify();
                });
            }
            if !h && *pressed.read(cx) {
                pressed.update(cx, |v, cx| {
                    *v = false;
                    cx.notify();
                });
            }
        }
    }

    fn on_down(&self) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let pressed = self.pressed.clone();
        move |_ev: &MouseDownEvent, _window: &mut Window, cx: &mut App| {
            pressed.update(cx, |v, cx| {
                if !*v {
                    *v = true;
                    cx.notify();
                }
            });
        }
    }

    fn on_up(&self) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
        let pressed = self.pressed.clone();
        move |_ev: &MouseUpEvent, _window: &mut Window, cx: &mut App| {
            if *pressed.read(cx) {
                pressed.update(cx, |v, cx| {
                    *v = false;
                    cx.notify();
                });
            }
        }
    }
}

impl RowFx {
    /// Opacity with the `.press` dip applied (scale(.97) emulated on boxes).
    fn press_opacity(&self) -> f32 {
        1.0 - 0.07 * self.press
    }
}

/// Ghost trigger background: transparent → ink/5 on hover (or ink/5 while open).
fn ghost_trigger_bg(p: &Palette, fx: RowFx, open: bool) -> Hsla {
    if open {
        with_alpha(p.ink, 0.05)
    } else {
        mix_hsla(with_alpha(p.ink, 0.0), with_alpha(p.ink, 0.05), fx.hover)
    }
}

/// Ghost trigger label color: ink-soft → ink on hover, ink while open.
fn ghost_trigger_fg(p: &Palette, fx: RowFx, open: bool) -> Hsla {
    if open {
        p.ink.into()
    } else {
        mix_hsla(p.ink_soft.into(), p.ink.into(), fx.hover)
    }
}

/// Animated row fill: `base` at rest → `hover` on hover (both Hsla).
fn row_bg(base: Hsla, hover: Hsla, fx: RowFx) -> Hsla {
    mix_hsla(base, hover, fx.hover)
}

/// Upstream Tooltip pill: paper bg, ink 11.5px medium, rounded-md px-2.5 py-1,
/// shadow-md, fading/rising in over 140ms ease-out.
fn tooltip_pill(anim_key: &'static str, label: &'static str, p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .whitespace_nowrap()
        .rounded(px(6.))
        .border_1()
        .border_color(with_alpha(p.ink, 0.08))
        .bg(p.paper)
        .px(px(10.))
        .py(px(4.))
        .text_size(px(11.5))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink)
        .shadow(vec![soft_shadow(p, 4.0, 6.0, -1.0, 0.10), soft_shadow(p, 2.0, 4.0, -2.0, 0.10)])
        .child(label)
        .with_animation(
            anim_key,
            Animation::new(Duration::from_millis(140)).with_easing(ease_out_soft()),
            |d: Div, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
        )
        .into_any_element()
}

/// Small message-action icon button (28px, 14px icon): ghost hover fill,
/// press dip, optional active tint, and a tooltip pill above it while hovered.
impl Root {
    /// Beside a group chat bubble, shown on hover (React's bar beside GroupBubble): Edit and the
    /// time beside yours; Copy, Regenerate (the newest reply), Fork, Bad response and the time
    /// beside a member's.
    pub(crate) fn group_bubble_actions(&self, chat_key: &str, chat: &UiChat, idx: usize, live: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(msg) = chat.messages.get(idx) else { return div().into_any_element() };
        let prefix = format!("gb_{}_{idx}", sanitize_id(chat_key));
        let key = chat_key.to_string();
        let mut bar = div().flex().flex_row().items_center().gap(px(2.)).flex_none().whitespace_nowrap();
        let time = format_time(msg.created_at);
        if msg.role == Role::User {
            if !live {
                bar = bar.child(message_action_button(format!("{prefix}_edit").into(), format!("msgact.{prefix}.edit"), IconName::Pencil, false, "Edit", &p, window, cx, move |this, _ev: &ClickEvent, window, cx| {
                    this.start_edit(&key, idx, window, cx)
                }));
            }
            return bar.child(div().mx(px(4.)).text_size(px(11.)).text_color(p.ink_faint).child(time)).into_any_element();
        }
        let copy_key = format!("msg:{chat_key}:{idx}");
        let copied = self.copied_key() == Some(copy_key.as_str());
        let text = msg.text.clone();
        bar = bar.child(message_action_button(format!("{prefix}_copy").into(), format!("msgact.{prefix}.copy"), if copied { IconName::Check } else { IconName::Copy }, false, if copied { "Copied" } else { "Copy" }, &p, window, cx, move |this, _ev: &ClickEvent, _w, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            this.copy_feedback(&copy_key, cx);
        }));
        if idx + 1 == chat.messages.len() && !live && last_user_text(chat).is_some() {
            let k = key.clone();
            bar = bar.child(message_action_button(format!("{prefix}_regen").into(), format!("msgact.{prefix}.regen"), IconName::RefreshCcw, false, "Regenerate", &p, window, cx, move |this, _ev: &ClickEvent, window, cx| {
                this.regenerate_reply(&k, idx, window, cx)
            }));
        }
        let (k, id) = (key.clone(), msg.id.clone());
        bar = bar.child(message_action_button(format!("{prefix}_fork").into(), format!("msgact.{prefix}.fork"), IconName::GitFork, false, "Fork from here", &p, window, cx, move |this, _ev: &ClickEvent, _w, cx| {
            this.fork_from_message(&k, idx, &id, cx)
        }));
        let bad = msg.feedback.as_deref() == Some("bad");
        let (k, id) = (key, msg.id.clone());
        bar = bar.child(message_action_button(format!("{prefix}_bad").into(), format!("msgact.{prefix}.bad"), IconName::ThumbsDown, bad, if bad { "Feedback logged" } else { "Bad response" }, &p, window, cx, move |this, _ev: &ClickEvent, _w, cx| {
            this.flag_bad_response(&k, idx, &id, cx)
        }));
        bar.child(div().mx(px(4.)).text_size(px(11.)).text_color(p.ink_faint).child(time)).into_any_element()
    }
}

fn message_action_button(
    id: SharedString,
    feel_key: String,
    icon: IconName,
    active: bool,
    tooltip: &'static str,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
    on_click: impl Fn(&mut Root, &ClickEvent, &mut Window, &mut Context<Root>) + 'static,
) -> AnyElement {
    let feel = RowFeel::new(feel_key, window, cx);
    let fx = feel.sample(window, cx);
    let bg: Hsla = if active {
        p.overlay_selected.into()
    } else {
        mix_hsla(with_alpha(p.ink, 0.0), with_alpha(p.ink, 0.05), fx.hover)
    };
    let fg = if active {
        p.error
    } else if fx.hover > 0.5 {
        p.ink
    } else {
        p.ink_muted
    };
    let btn = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(6.))
        .bg(bg)
        .cursor_pointer()
        .opacity(1.0 - 0.07 * fx.press)
        .on_hover(feel.on_hover())
        .on_mouse_down(MouseButton::Left, feel.on_down())
        .on_mouse_up(MouseButton::Left, feel.on_up())
        .on_mouse_up_out(MouseButton::Left, feel.on_up())
        .on_click(cx.listener(on_click))
        .child(widgets::icon(icon, fg, 14.));
    let mut wrap = div().relative().flex().flex_none().items_center().child(btn);
    if fx.hovered {
        wrap = wrap.child(
            div()
                .absolute()
                .bottom(px(32.))
                .left(px(0.))
                .right(px(0.))
                .flex()
                .justify_center()
                .child(tooltip_pill("chat_tooltip_msg_action", tooltip, p)),
        );
    }
    wrap.into_any_element()
}

/// A hosted model row's click while signed out: open the sign-in page.
const SIGN_IN_ROW: &str = "__sign_in__";

fn format_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let ms = if ts > 10_000_000_000 { ts } else { ts * 1000 };
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%-I:%M %p").to_string())
        .unwrap_or_default()
}

fn seconds_since_midnight() -> u32 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    now.hour() * 3600 + now.minute() * 60
}


// ---------------------------------------------------------------------------
// Root impl
// ---------------------------------------------------------------------------

impl Root {
    pub(crate) fn set_composer_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_composer_set = None;
        self.composer.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn send_prompt(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_composer_text(text, window, cx);
        self.send_message(window, cx);
    }

    /// Wheel/trackpad scroll on the message list. While a reply streams (or
    /// thinks, or builds an artifact) the app follows it at the bottom. If the
    /// user scrolls up, auto-follow pauses so earlier messages can be read;
    /// scrolling back to the bottom (or sending a message) resumes it.
    pub(crate) fn on_messages_scroll(
        &mut self,
        ev: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = ev.delta.pixel_delta(window.line_height());
        let max_y = self.scroll.max_offset().y.max(px(0.0));
        if max_y <= px(0.0) {
            if !self.stream_follow {
                self.stream_follow = true;
                cx.notify();
            }
            return;
        }
        let cur = self.scroll.offset().y;
        let next = (cur + delta.y).clamp(-max_y, px(0.0));
        let follow = next <= -(max_y - px(8.0));
        if follow != self.stream_follow {
            self.stream_follow = follow;
            // Shows/hides the floating "Jump to latest" button.
            cx.notify();
        }
    }

    /// Scrolls to the newest message and resumes auto-follow while a reply streams.
    pub(crate) fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        self.stream_follow = true;
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Answers a question card (option click or free-text row): clears the input, answers and refocuses.
    fn chat_answer(&mut self, answer: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_question_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.answer_question(answer, cx);
        self.focus_composer(window, cx);
    }

    /// Collapses/expands the process panel; once clicked, auto open/close stops for this reply.
    fn toggle_process(&mut self, chat_key: &str, msg_idx: usize, cx: &mut Context<Self>) {
        if let Some(m) = self.chats.get_mut(chat_key).and_then(|c| c.messages.get_mut(msg_idx)) {
            let expanded = if m.tools_manual { m.tools_open } else { m.streaming && m.text.trim().is_empty() };
            m.tools_manual = true;
            m.tools_open = !expanded;
            cx.notify();
        }
    }

    fn toggle_tool(&mut self, chat_key: &str, msg_idx: usize, tool_idx: usize, cx: &mut Context<Self>) {
        if let Some(t) = self
            .chats
            .get_mut(chat_key)
            .and_then(|c| c.messages.get_mut(msg_idx))
            .and_then(|m| m.tools.get_mut(tool_idx))
        {
            t.expanded = !t.expanded;
            cx.notify();
        }
    }

    pub(crate) fn toggle_subagent(&mut self, chat_key: &str, msg_idx: usize, sub_idx: usize, cx: &mut Context<Self>) {
        if let Some(sub) = self
            .chats
            .get_mut(chat_key)
            .and_then(|c| c.messages.get_mut(msg_idx))
            .and_then(|m| m.subagents.get_mut(sub_idx))
        {
            sub.expanded = !sub.expanded;
            cx.notify();
        }
    }

    fn preset_icon(&self) -> IconName {
        match self.prefs.mode() {
            "edit" => IconName::ShieldCheck,
            "plan" => IconName::NotebookPen,
            "full" => IconName::ShieldAlert,
            _ => IconName::Hand,
        }
    }

    fn preset_label(&self) -> &'static str {
        match self.prefs.mode() {
            "edit" => "Edit automatically",
            "plan" => "Plan first",
            "full" => "Full access",
            _ => "Ask before changes",
        }
    }

    pub(crate) fn render_chat(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // While the first message is being sent the landing stays mounted and collapses.
        if self.landing_exiting {
            return self.render_landing(window, cx);
        }
        let p = self.palette;
        let active = self
            .active_chat_id
            .as_deref()
            .map(|id| self.resolve_chat_key(id))
            .and_then(|key| self.chats.get(&key).map(|c| (key, c)));
        match active {
            Some((key, chat)) if chat.loaded || !chat.messages.is_empty() => self.render_conversation(&key, chat, window, cx),
            Some((_key, chat)) if chat.loading => div()
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .bg(p.paper)
                .child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .child(self.drag_band(cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .text_color(p.ink_muted)
                        .child("Loading chat…"),
                )
                .into_any_element(),
            Some((key, chat)) if chat.error.is_some() => div()
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .bg(p.paper)
                .child(div().absolute().top(px(0.)).left(px(0.)).right(px(0.)).child(self.drag_band(cx)))
                .child(div().text_size(px(13.)).text_color(p.ink_muted).child("Couldn't open this chat. Your messages are still saved."))
                .child(widgets::button("chat_open_again", "Try again", widgets::BtnKind::Secondary, &p, false, cx, move |this, _w, cx| {
                    this.load_chat(&key);
                    cx.notify();
                }))
                .into_any_element(),
            _ => self.render_landing(window, cx),
        }
    }

    // --- Landing ---

    fn render_landing(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let first_name = self
            .settings
            .get("profile")
            .and_then(|pr| pr.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                self.user
                    .as_ref()
                    .and_then(|u| u.get("name").and_then(Value::as_str))
                    .map(|n| n.split_whitespace().next().unwrap_or(n).to_string())
            })
            .or_else(|| {
                let n = self.me.get("name").and_then(Value::as_str).unwrap_or("");
                (!n.is_empty()).then(|| n.split_whitespace().next().unwrap_or(n).to_string())
            })
            .unwrap_or_else(|| "friend".into());

        let secs = seconds_since_midnight();
        let (greeting, with_name) = if secs < 5 * 3600 {
            ("Still up", true)
        } else if secs < 12 * 3600 {
            ("Good morning", true)
        } else if secs < 17 * 3600 {
            ("Good afternoon", true)
        } else if secs < 22 * 3600 {
            ("Good evening", true)
        } else {
            ("Burning the late night oil", false)
        };
        let heading_text = if with_name {
            format!("{greeting}, {first_name}.")
        } else {
            greeting.to_string()
        };
        let mut highlight = None;
        if with_name {
            let start = greeting.len() + 2;
            let end = start + first_name.len();
            highlight = Some((
                start..end,
                HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    color: Some(p.ink_soft.into()),
                    ..Default::default()
                },
            ));
        }
        let heading = {
            let styled = if let Some(h) = highlight {
                StyledText::new(heading_text).with_highlights([h])
            } else {
                StyledText::new(heading_text).with_highlights(Vec::new())
            };
            div()
                .w_full()
                .text_size(px(42.))
                .line_height(px(48.))
                .font_family("Instrument Serif")
                .font_weight(FontWeight::NORMAL)
                .text_color(p.ink)
                .text_center()
                .child(styled)
        };

        let exiting = self.landing_exiting;
        let vh = f32::from(window.viewport_size().height) / 100.0;

        // Column: -4vh at rest; collapses to -18vh, scale 0.92, opacity 0 over 400ms.
        let col = div()
            .w_full()
            .max_w(px(720.))
            .flex()
            .flex_col()
            .items_center()
            .child(heading)
            .child(div().w_full().mt(px(32.)).child(self.render_composer(window, cx, true)));

        let col_el: AnyElement = if exiting {
            col.with_animation(
                "landing_exit_collapse",
                Animation::new(Duration::from_millis(400)).with_easing(ease_smooth()),
                move |d: Div, t| {
                    // translate-y: -4vh → -18vh; scale 0.92 rendered as width 720 → 662; opacity → 0.
                    let e = 1.0 - (1.0 - t).powi(2);
                    d.max_w(px(720.0 - 57.6 * t))
                        .relative()
                        .top(px(-4.0 * vh - 14.0 * vh * e))
                        .opacity((1.0 - t).max(0.0))
                },
            )
            .into_any_element()
        } else {
            col.relative().top(px(-4.0 * vh)).into_any_element()
        };

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            // Top strip drags the window on the new-chat screen too (no chat
            // header there); interactive content is centered well below it.
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(px(0.))
                    .child(self.drag_band(cx)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(24.))
                    .child(col_el),
            )
            .into_any_element()
    }

    // --- Conversation ---

    /// Compact header control: h-26 rounded-md border-line bg-paper px-2 py-1 text-[11px] font-medium gap-1.
    fn chat_header_btn<F>(&self, id: &'static str, label: &'static str, p: &Palette, open: bool, on_click: F, content: AnyElement) -> Stateful<Div>
    where
        F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        div()
            .id(id)
            // The name stays when the label is hidden in a narrow window.
            .role(gpui::Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(26.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.line)
            .when(open, move |d| d.bg(p.overlay_hover))
            .when(!open, move |d| d.bg(p.paper))
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .whitespace_nowrap()
            .cursor_pointer()
            // Keep the header's title-bar drag strip from swallowing clicks
            // on the Versions / Export buttons.
            .occlude()
            .active(move |s| s.opacity(0.8))
            .hover(move |s| s.bg(p.overlay_hover))
            .on_click(on_click)
            .child(content)
    }

    /// Floating gradient header over the message list: title (inline rename), drag spacer,
    /// cost caption, Versions and Export dropdowns. Right side keeps 150px caption clearance.
    /// Too narrow for every label: header and composer buttons go icon-only, like the desktop app, so nothing overlaps.
    fn chat_compact(&self, window: &Window, panel_open: bool) -> bool {
        let pane = f32::from(window.viewport_size().width) - if self.sidebar_open { 258.0 } else { 10.0 };
        // The side panel takes up to 560px (render_chat), and covers the chat instead below 760px.
        let chat_w = if panel_open && pane >= 760.0 { pane - (pane * 0.46).clamp(400.0, 560.0) } else { pane };
        chat_w < 660.0
    }

    fn render_chat_header(&self, chat_key: &str, chat: &UiChat, p: &Palette, panel_open: bool, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let title = chat.display_title();
        let mut left = div().flex().flex_row().items_center().min_w(px(0.));
        // A group chat shows who's in it before its name, as React's header does.
        let group = crate::ui::views::crew_extras::is_group(chat);
        if group {
            left = left.child(self.render_group_faces(chat, cx));
        }
        if self.chat_renaming {
            let input_wrap = div()
                .flex()
                .flex_row()
                .items_center()
                .rounded(px(4.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .px(px(8.))
                .py(px(2.))
                .w(px(220.))
                .occlude()
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key.to_string() == "escape" {
                        this.chat_cancel_rename(window, cx);
                    }
                }))
                .child(
                    Input::new(&self.chat_title_input)
                        .bordered(false)
                        .appearance(false)
                        .text_size(px(13.))
                        .w_full(),
                );
            let check = div()
                .id("chat_rename_ok")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(px(6.))
                .cursor_pointer()
                .occlude()
                .active(move |s| s.opacity(0.7))
                .hover(move |s| s.bg(p.overlay_hover))
                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.chat_commit_rename(window, cx)))
                .child(widgets::icon(IconName::Check, p.ink_muted, 14.));
            let cancel = div()
                .id("chat_rename_cancel")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded(px(6.))
                .cursor_pointer()
                .occlude()
                .active(move |s| s.opacity(0.7))
                .hover(move |s| s.bg(p.overlay_hover))
                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.chat_cancel_rename(window, cx)))
                .child(widgets::icon(IconName::X, p.ink_muted, 14.));
            left = left.child(div().flex().flex_row().items_center().gap(px(4.)).child(input_wrap).child(check).child(cancel));
        } else {
            let title_for_rename = title.clone();
            let pencil: AnyElement = if self.chat_title_hover {
                div()
                    .flex()
                    .flex_none()
                    .with_animation(
                        "chat_title_pencil_in",
                        Animation::new(Duration::from_millis(140)).with_easing(ease_out_soft()),
                        |d: Div, t| d.opacity(t),
                    )
                    .child(widgets::icon(IconName::Pencil, p.ink_faint, 12.))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_none()
                    .opacity(0.0)
                    .child(widgets::icon(IconName::Pencil, p.ink_faint, 12.))
                    .into_any_element()
            };
            let title_btn = div()
                .id("chat_title_btn")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .min_w(px(0.))
                .rounded(px(6.))
                .px(px(6.))
                .py(px(4.))
                .cursor_pointer()
                .occlude()
                .active(move |s| s.opacity(0.85))
                .hover(move |s| s.bg(p.overlay_hover))
                .on_hover(cx.listener(|this, hovered: &bool, _w, cx| {
                    if this.chat_title_hover != *hovered {
                        this.chat_title_hover = *hovered;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                    this.chat_begin_rename(&title_for_rename, window, cx);
                }))
                .child(
                    div()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child(title.clone()),
                )
                .child(pencil);
            left = left.child(title_btn);
        }
        if group {
            left = left.child(div().ml(px(6.)).child(self.render_group_members(chat_key, chat, cx)));
        }

        // Empty middle strip: initiates the window drag (children opt out by owning the pointer).
        let drag_spacer = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(16.))
            .self_stretch()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev: &MouseDownEvent, window, _cx| {
                    window.start_window_move();
                }),
            );

        let mut right = div().flex().flex_row().items_center().gap(px(8.)).flex_none();
        let cost = chat_usage_cost(chat);
        if cost > 0.0 && !panel_open {
            let caption = if cost < 1.0 { format!("${cost:.3} used") } else { format!("${cost:.2} used") };
            right = right.child(div().mr(px(4.)).text_size(px(11.)).text_color(p.ink_faint).whitespace_nowrap().child(caption));
        }

        // Versions (branch history) dropdown.
        let versions_open = self.chat_versions_open;
        let versions_btn = self.chat_header_btn(
            "chat_versions_btn",
            "Versions",
            p,
            versions_open,
            cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.chat_versions_open = !this.chat_versions_open;
                this.chat_export_open = false;
                if this.chat_versions_open {
                    this.chat_branches_load(cx);
                }
                cx.notify();
            }),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(widgets::icon(IconName::ClockArrowUp, p.ink, 12.))
                .when(!compact, |d| d.child("Versions"))
                .into_any_element(),
        )
        .when(compact, |d| d.tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Versions").build(window, cx)));
        let mut versions_wrap = div().relative().flex().flex_none().child(versions_btn);
        if versions_open {
            // One highlight slides between the versions (React's GlideGroup); rows are measured.
            let glide = crate::ui::motion::Glide::new("chat.versions.glide", window, cx);
            let note = |text: String| {
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .line_height(px(19.5))
                    .text_color(p.ink_muted)
                    .whitespace_normal()
                    .child(text)
                    .into_any_element()
            };
            let rows: Vec<AnyElement> = match &self.chat_branches {
                None => vec![note("Loading…".into())],
                Some((_, Err(e))) => vec![note(e.clone())],
                Some((_, Ok(list))) if list.is_empty() => vec![note(
                    "Nothing here yet. When you edit a message you already sent, the replies that came after it are kept here so you can bring them back.".into(),
                )],
                Some((_, Ok(list))) => list
                    .iter()
                    .rev()
                    .enumerate()
                    .map(|(i, b)| {
                        let id = b.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                        let n = b.get("message_count").and_then(Value::as_u64).unwrap_or(0);
                        let preview = b.get("preview").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).unwrap_or("(empty)");
                        let when = b
                            .get("created_at")
                            .and_then(Value::as_i64)
                            .and_then(chrono::DateTime::from_timestamp_millis)
                            .map(|d| d.with_timezone(&chrono::Local).format("%b %-d, %-I:%M %p").to_string())
                            .unwrap_or_default();
                        let restore_id = id.clone();
                        let delete_id = id.clone();
                        div()
                            .id(SharedString::from(format!("chat_branch_row_{id}")))
                            .relative()
                            .child(glide.probe(i))
                            .on_hover({ let enter = glide.enter(i); move |h: &bool, w: &mut Window, cx: &mut App| enter(*h, w, cx) })
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .w_full()
                            .child(
                                div()
                                    .id(SharedString::from(format!("chat_branch_{id}")))
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.))
                                    .rounded(px(8.))
                                    .px(px(10.))
                                    .py(px(6.))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                                        this.chat_branch_action(restore_id.clone(), true, cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.ink)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .overflow_hidden()
                                            .child(format!("{n} message{} — {preview}", if n == 1 { "" } else { "s" })),
                                    )
                                    .child(div().text_size(px(11.)).text_color(p.ink_faint).child(when)),
                            )
                            .child(ask_button(format!("chat_branch_del_{id}"), "Delete", Confirm {
                                title: "Delete this version?".into(),
                                body: "Its messages are removed for good. The chat you have open stays as it is.".into(),
                                keep: "Keep version".into(),
                                confirm: "Delete version".into(),
                                action: act(move |this, _, cx| this.chat_branch_action(delete_id.clone(), false, cx)),
                            }, p, cx))
                            .into_any_element()
                    })
                    .collect(),
            };
            let hl = glide.highlight(|i| glide.measured(i).0, None, |i| glide.measured(i).1, p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.));
            let panel = div()
                .id("chat_versions_panel")
                .relative()
                .on_hover(glide.leave())
                .child(glide.probe_root())
                .child(hl)
                .flex()
                .flex_col()
                .w(px(320.))
                .max_h(px(360.))
                .overflow_y_scroll()
                .p(px(4.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_raised)
                .shadow(shadow_pop(p))
                .on_mouse_down(MouseButton::Left, swallow_mouse_down)
                .children(rows);
            versions_wrap = versions_wrap.child(
                div().absolute().top(relative(1.0)).mt(px(4.)).right(px(0.)).child(
                    panel.with_animation(
                        "chat_versions_panel_in",
                        Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
                        |d: Stateful<Div>, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
                    ),
                ),
            );
        }

        // Export dropdown: Markdown / JSON to clipboard.
        let export_open = self.chat_export_open;
        let export_btn = self.chat_header_btn(
            "chat_export_btn",
            "Export",
            p,
            export_open,
            cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.chat_export_open = !this.chat_export_open;
                this.chat_versions_open = false;
                cx.notify();
            }),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(widgets::icon(IconName::Download, p.ink, 12.))
                .when(!compact, |d| d.child("Export"))
                .child(widgets::icon(IconName::ChevronDown, p.ink_muted, 12.))
                .into_any_element(),
        )
        .when(compact, |d| d.tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Export").build(window, cx)));
        let mut export_wrap = div().relative().flex().flex_none().child(export_btn);
        if export_open {
            let export_md = chat_to_markdown(chat);
            let export_json = chat_to_json(chat);
            // One highlight slides between the two items (React's GlideGroup); both are one line tall.
            let glide = crate::ui::motion::Glide::new("chat.export.glide", window, cx);
            let md_item = div()
                .id("chat_export_md")
                .relative()
                .child(glide.probe(0))
                .on_hover({ let enter = glide.enter(0); move |h: &bool, w: &mut Window, cx: &mut App| enter(*h, w, cx) })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .w_full()
                .rounded(px(6.))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .active(move |s| s.opacity(0.8))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(export_md.clone()));
                    this.chat_export_open = false;
                    this.toast("Chat copied as Markdown");
                    cx.notify();
                }))
                .child("Export as Markdown (.md)");
            let json_item = div()
                .id("chat_export_json")
                .relative()
                .child(glide.probe(1))
                .on_hover({ let enter = glide.enter(1); move |h: &bool, w: &mut Window, cx: &mut App| enter(*h, w, cx) })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .w_full()
                .rounded(px(6.))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .active(move |s| s.opacity(0.8))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(export_json.clone()));
                    this.chat_export_open = false;
                    this.toast("Chat copied as JSON");
                    cx.notify();
                }))
                .child("Export as JSON (.json)");
            let hl = glide.highlight(|i| glide.measured(i).0, None, |i| glide.measured(i).1, p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.));
            let panel = div()
                .id("chat_export_panel")
                .relative()
                .on_hover(glide.leave())
                .child(glide.probe_root())
                .child(hl)
                .flex()
                .flex_col()
                // React's 170px, growing for the longer label (native text runs a little wider).
                .min_w(px(170.))
                .p(px(4.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_raised)
                .shadow(shadow_pop(p))
                .child(md_item)
                .child(json_item);
            export_wrap = export_wrap.child(
                div().absolute().top(relative(1.0)).mt(px(4.)).right(px(0.)).child(
                    panel.with_animation(
                        "chat_export_panel_in",
                        Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
                        |d: Stateful<Div>, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
                    ),
                ),
            );
        }
        // With the artifact panel open the chat column is narrow: keep just the
        // Export menu and drop the cost caption + Versions pill so the title has room.
        right = if panel_open {
            right.child(export_wrap)
        } else {
            right.child(versions_wrap).child(export_wrap)
        };

        // A solid strip covers the title and buttons so scrolled messages never show
        // through them; below it a 12px fade lets the text slip under softly
        // instead of being sliced off at the strip's edge. The fade ends at 56px,
        // where the message list's top padding ends, so a chat at rest is untouched.
        let header_fade = linear_gradient(
            180.0,
            linear_color_stop(p.paper, 0.0),
            linear_color_stop(with_alpha(p.paper, 0.0), 1.0),
        );
        // With the panel open, the caption buttons float over the panel rather
        // than the chat column, so the chat header reclaims that right gutter.
        let gutter_left = if panel_open { 14.0 } else if self.sidebar_open { 20.0 } else if super::TRAFFIC_LIGHTS { 146.0 } else { 72.0 };
        let gutter_right = if panel_open { 14.0 } else if super::TRAFFIC_LIGHTS { 20.0 } else { 150.0 };
        let _ = chat_key;
        div()
            .id("chat_header_drag")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .flex()
            .justify_center()
            .py(px(10.))
            .pl(px(gutter_left))
            .pr(px(gutter_right))
            .rounded_t(px(13.)) // the pane's corners: GPUI doesn't clip children to them
            // The whole header strip is a Windows title-bar drag area: grab
            // any empty spot (around the title, cost, gutters) to move the
            // window. Interactive header controls are `.occlude()`d above so
            // they keep their clicks; the caption cluster paints later and wins.
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(px(0.))
                    .h(px(44.))
                    .rounded_t(px(13.))
                    .bg(p.paper),
            )
            .child(div().absolute().top(px(44.)).left(px(0.)).right(px(0.)).h(px(12.)).bg(header_fade))
            .child(
                div()
                    .w_full()
                    .max_w(px(748.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(left)
                    .child(drag_spacer)
                    .child(right),
            )
            .into_any_element()
    }

    fn render_conversation(&self, chat_key: &str, chat: &UiChat, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let streaming_here = self.is_chat_streaming(chat_key);

        // Message list: mx-auto max-w-[748px] flex-col gap-5 px-6 pt-14 pb-8.
        // The web's 748px column has px-6 inside it: 700px of content, the composer's width.
        // A crew group chat is a thread of bubbles that sets its own spacing (React's GroupThread).
        let bubbles = crate::ui::views::crew_extras::is_group(chat);
        let group_slots = if bubbles { crate::ui::views::group_bubbles::slots(chat, crate::ui::views::group::is_blank, &self.crew_members, &self.group_replying(chat_key)) } else { Vec::new() };
        let mut list = div().flex().flex_col().w_full().max_w(px(700.)).gap(px(if bubbles { 0. } else { 20. }));
        if chat.messages.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(13.))
                    .text_color(p.ink_muted)
                    .child("Send a message to start this chat."),
            );
        }
        let msg_count = chat.messages.len();

        // Extra room below the last message so the floating stack never covers it
        // (upstream pads the list by the measured composer height).
        let todo_pad = if chat.todos.is_empty() {
            0.0
        } else {
            let all_done = chat.todos.iter().all(|t| t.status == "completed");
            let pref = if self.todo_collapsed_chat.as_deref() == Some(chat_key) { self.todo_collapsed } else { None };
            if pref.unwrap_or(all_done) {
                54.0
            } else {
                54.0 + chat.todos.len().min(5) as f32 * 31.0 + 20.0
            }
        };
        let bottom_pad = 204.0
            + todo_pad
            + if chat.error.is_some() { 56.0 } else { 0.0 }
            + if chat.limit.is_some() { 80.0 } else { 0.0 }
            + if chat.needs_setup.is_some() { 68.0 } else { 0.0 }
            + if !chat.pending_gates.is_empty() { 220.0 } else { 0.0 }
            + if chat.pending_question.is_some() { 190.0 } else { 0.0 };

        // Artifact side panel (only when it belongs to this chat).
        let open_artifact = self.artifact_open.as_ref().filter(|o| o.chat_key == chat_key).cloned();

        // Geometry for inline artifact previews: the message-body width and the
        // vertical band of the thread that sits between the floating header and
        // the composer/drawer. Interactive HTML previews are clipped to this band.
        let inline_layout = {
            let viewport_w = window.viewport_size().width.as_f32();
            let viewport_h = window.viewport_size().height.as_f32();
            let sidebar_w = if self.sidebar_open { 248.0 } else { 0.0 };
            let maximized = window.is_maximized() || window.is_fullscreen() || window.is_simple_fullscreen();
            let seam = if maximized { 0.0 } else { 5.0 };
            let pane_w = (viewport_w - sidebar_w - 2.0 * seam).max(300.0);
            let split = pane_w >= 760.0;
            let extra_overlay = (bottom_pad - 204.0).max(0.0);
            // Native WebView2 children always paint above GPUI-drawn content.
            // Hide them while a GPUI popover/menu (slash menu, model picker,
            // export menu, account menu, …) or the overlay artifact panel is
            // open, so those overlays are never covered by an embedded page.
            let overlay_open = self.slash_open
                || self.mention_open(cx)
                || self.preset_menu_open
                || self.crew_menu_open
                || self.show_model_picker
                || self.effort_menu_open
                || self.mic_menu_open
                || self.chat_export_open
                || self.chat_versions_open
                || self.account_menu_open
                || self.group_menu_open()
                || (open_artifact.is_some() && !split);
            InlineArtifactLayout {
                width: self.chat_body_width(window),
                clip_top: 54.0,
                clip_bottom: (viewport_h - 142.0 - extra_overlay).max(140.0),
                allow_webview: !overlay_open,
            }
        };

        // Fork motion: the source thread splits at the clicked reply, and the
        // freshly copied thread's halves converge in its own chat.
        let fork_split_idx = self
            .fork_split
            .as_ref()
            .and_then(|(k, split_idx)| (self.resolve_chat_key(k) == chat_key).then_some(*split_idx));
        let fork_merge_seq = self
            .fork_merge
            .as_ref()
            .and_then(|(k, seq)| (self.resolve_chat_key(k) == chat_key).then_some(*seq));
        for (idx, msg) in chat.messages.iter().enumerate() {
            let is_last = idx + 1 == msg_count;
            if crate::ui::views::group::is_blank(msg) {
                continue;
            }
            let prefix = format!("md_{}_{}", sanitize_id(chat_key), idx);
            let slot = group_slots.get(idx).and_then(Option::as_ref);
            let editing = self.editing_msg.as_ref() == Some(&(chat_key.to_string(), idx));
            let bubble = slot.filter(|_| !editing).and_then(|slot| self.render_group_bubble(chat_key, chat, idx, slot, streaming_here, &prefix, window, cx));
            let p = self.palette;
            let row = div()
                .w_full()
                .when_some(slot, |d, slot| {
                    // React: 20px above a divider (none over the first message), 14px under it.
                    match slot.divider.clone() {
                        Some(label) => d
                            .child(div().w_full().mt(px(if slot.top { 0. } else { 20. })).text_center().text_size(px(11.5)).line_height(px(16.)).text_color(p.ink_muted).child(label))
                            .child(div().h(px(14.))),
                        None => d.pt(px(slot.gap)),
                    }
                })
                .when(bubble.is_none(), |d| d.children(self.group_reply_label(chat, idx)))
                .child(match bubble.or_else(|| self.render_room_message(chat, idx, &prefix, window, cx)) {
                    Some(theirs) => theirs,
                    None => {
                        let (font, size) = self.prefs.look.reply_style();
                        crate::ui::markdown_view::with_reply_style(font, size, || {
                            self.render_message(chat_key, chat, idx, msg, streaming_here, is_last, inline_layout, window, cx)
                        })
                    }
                })
                .when_some(slot.and_then(|slot| slot.seen.clone()), |d, seen| d.child(div().w_full().mt(px(4.)).text_right().text_size(px(11.5)).line_height(px(16.)).text_color(p.ink_muted).child(seen)));
            let row = if let Some(split_idx) = fork_split_idx {
                if idx <= split_idx {
                    // Kept side lifts slightly toward the new chat.
                    row.with_animation(
                        SharedString::from(format!("{prefix}_fork_split_keep_{}", self.fork_seq)),
                        Animation::new(Duration::from_millis(FORK_SPLIT_MS)).with_easing(ease_smooth()),
                        |d: Div, t| d.relative().top(px(-6.0 * t)),
                    )
                    .into_any_element()
                } else {
                    // Discarded tail drifts down and fades out.
                    row.with_animation(
                        SharedString::from(format!("{prefix}_fork_split_drop_{}", self.fork_seq)),
                        Animation::new(Duration::from_millis(FORK_SPLIT_MS)).with_easing(ease_smooth()),
                        |d: Div, t| d.relative().top(px(18.0 * t)).opacity((1.0 - t).max(0.0)),
                    )
                    .into_any_element()
                }
            } else if let Some(seq) = fork_merge_seq {
                // New chat: top and bottom halves start apart, then merge together.
                let dir = if idx < msg_count / 2 { -1.0 } else { 1.0 };
                row.with_animation(
                    SharedString::from(format!("{prefix}_fork_merge_{seq}")),
                    Animation::new(Duration::from_millis(FORK_MERGE_MS)).with_easing(ease_smooth()),
                    move |d: Div, t| {
                        d.relative()
                            .top(px(dir * 14.0 * (1.0 - t)))
                            .opacity(0.35 + 0.65 * t)
                    },
                )
                .into_any_element()
            } else {
                row.into_any_element()
            };
            list = list.child(row);
        }
        list = list.children(self.render_typing(chat_key, chat).into_iter().map(|t| div().when(bubbles, |d| d.mt(px(12.))).child(t))).child(div().h(px(2.)));

        let scroll = div()
            .id("messages_scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                this.on_messages_scroll(ev, window, cx);
            }))
            .px(px(24.))
            .pt(px(56.))
            .pb(px(bottom_pad))
            .child(div().w_full().flex().justify_center().child(list));

        // Thin always-visible scrollbar layered over the right edge of the thread.
        let scrollbar = Scrollbar::vertical(&self.scroll)
            .id("messages_scrollbar")
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(|styles| {
                styles
                    .track(|t| t.bg(with_alpha(p.ink, 0.0)).width(px(12.)))
                    .track_hover(|t| t.bg(with_alpha(p.ink, 0.03)).width(px(12.)))
                    .track_active(|t| t.bg(with_alpha(p.ink, 0.05)).width(px(12.)))
                    .thumb(|t| {
                        t.bg(with_alpha(p.ink, 0.20))
                            .width(px(4.))
                            .inset(px(4.))
                            .radius(px(2.))
                            .min_length(px(36.))
                    })
                    .thumb_hover(|t| {
                        t.bg(with_alpha(p.ink, 0.32))
                            .width(px(6.))
                            .inset(px(3.))
                            .radius(px(3.))
                    })
                    .thumb_active(|t| {
                        t.bg(with_alpha(p.ink, 0.42))
                            .width(px(6.))
                            .inset(px(3.))
                            .radius(px(3.))
                    })
            });

        let scroll_area = div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .w_full()
            .child(scroll)
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .w(px(12.))
                    .child(scrollbar),
            );

        // Floating gradient header over the message list.
        let compact = self.chat_compact(window, open_artifact.is_some());
        let header = self.render_chat_header(chat_key, chat, &p, open_artifact.is_some(), compact, window, cx);

        // Bottom floating stack: todo panel, notice, error, inline cards, composer.
        let mut bottom_col = div().w_full().max_w(px(700.)).flex().flex_col().gap(px(8.));

        if !chat.todos.is_empty() {
            bottom_col = bottom_col.child(self.render_todo_panel(chat_key, chat, cx));
        }

        if let Some(notice) = &chat.notice {
            if !notice.is_empty() && chat.error.is_none() {
                bottom_col = bottom_col.child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(7.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.line_soft)
                        .bg(p.paper_sunken)
                        .text_size(px(12.))
                        .text_color(p.ink_muted)
                        .whitespace_normal()
                        .child(notice.clone())
                        .with_animation(
                            "chat_notice_in",
                            Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
                            |d: Div, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
                        ),
                );
            }
        }

        if let Some(err) = &chat.error {
            let mut ebox = div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(error_border(&p))
                .bg(error_bg(&p))
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(error_text(&p))
                .child(div().mt(px(1.)).flex_none().child(widgets::icon(IconName::CircleAlert, p.error, 16.)))
                .child(div().flex_1().min_w(px(0.)).whitespace_normal().child(err.clone()));
            if !streaming_here {
                if let Some(last) = chat.last_user_message.clone().or_else(|| last_user_text(chat)) {
                    let retry = div()
                        .id("chat_retry")
                        .flex()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .h(px(32.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.paper)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .active(move |s| s.opacity(0.8))
                        .hover(move |s| s.bg(p.overlay_hover))
                        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                            this.retry_reply(&last, window, cx);
                        }))
                        .child(widgets::icon(IconName::RefreshCcw, p.ink_muted, 14.))
                        .child("Retry");
                    ebox = ebox.child(retry);
                }
            }
            bottom_col = bottom_col.child(ebox.with_animation(
                "chat_error_in",
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
                |d: Div, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
            ));
        }

        // Spend limit and missing setup: the main app's cards under the last message (ChatView.tsx).
        let small_button = move |id: &'static str, icon: Option<IconName>, label: &'static str, radius: f32| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .py(px(4.))
                .rounded(px(radius))
                .border_1()
                .border_color(p.line)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .active(move |s| s.opacity(0.8))
                .hover(move |s| s.bg(p.overlay_hover))
                .when_some(icon, |d, i| d.child(widgets::icon(i, p.ink, 14.)))
                .child(label)
        };
        let fade_in = |d: Div, t: f32| d.opacity(t).relative().top(px(2.0 * (1.0 - t)));
        if let Some(limit) = &chat.limit {
            bottom_col = bottom_col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(12.))
                    .gap_y(px(8.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper_raised)
                    .child(widgets::icon(IconName::Gauge, p.ink_muted, 16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(p.ink)
                            .whitespace_normal()
                            .child(limit.clone()),
                    )
                    .child(small_button("chat_open_usage", None, "Open Usage", 8.).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.open_view(View::Settings, window, cx);
                            this.open_settings_tab(SettingsTab::Usage, cx);
                        },
                    )))
                    .with_animation("chat_limit_in", Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()), fade_in),
            );
        }
        if let (Some(reason), false) = (&chat.needs_setup, streaming_here) {
            let last = chat.last_user_message.clone().or_else(|| last_user_text(chat));
            bottom_col = bottom_col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper_sunken)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(160.))
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(p.ink_muted)
                            .whitespace_normal()
                            .child(reason.clone()),
                    )
                    .child(small_button("chat_setup_settings", Some(IconName::Settings), "Open Settings", 6.).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.open_view(View::Settings, window, cx);
                            this.open_settings_tab(SettingsTab::Models, cx);
                        },
                    )))
                    .when_some(last, |d, last| {
                        d.child(small_button("chat_setup_retry", Some(IconName::RefreshCcw), "Retry", 6.).on_click(cx.listener(
                            move |this, _: &ClickEvent, window, cx| this.retry_reply(&last, window, cx),
                        )))
                    })
                    .with_animation("chat_setup_in", Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()), fade_in),
            );
        }

        // The composer slot morphs into the inline question / permission card (same 700px footprint),
        // matching upstream where the card replaces the composer body instead of stacking above it.
        if let Some(gate) = chat.pending_gates.first() {
            bottom_col = bottom_col.child(self.render_permission_card(chat_key, gate, cx));
        } else if let Some(q) = &chat.pending_question {
            bottom_col = bottom_col.child(self.render_question_card(chat_key, q, cx));
        } else {
            bottom_col = bottom_col.child(self.render_composer(window, cx, false));
        }

        // Fade the bottom bar into the thread (bg-gradient-to-t from-paper via-paper/95 to-transparent).
        // bg-gradient-to-t from-paper via-paper/95 to-transparent: the stack's own
        // background fades the thread out behind the composer.
        let paper_clear = with_alpha(p.paper, 0.0);
        let paper_solid = with_alpha(p.paper, 1.0);
        let bottom_bg = linear_gradient(
            180.0,
            linear_color_stop(paper_clear, 0.0),
            linear_color_stop(paper_solid, 0.30),
        );
        let bottom = div()
            .absolute()
            .bottom(px(0.))
            .left(px(0.))
            .right(px(0.))
            .flex()
            .flex_col()
            .items_center()
            .px(px(24.))
            .pb(px(20.))
            .pt(px(40.))
            .rounded_b(px(13.))
            .bg(bottom_bg)
            .child(bottom_col);

        let mut chat_area = div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .relative()
            .flex()
            .flex_col()
            .bg(p.paper)
            .child(scroll_area);

        // Floating "Jump to latest" pill when the reader has scrolled up.
        if !self.stream_follow {
            let jump_btn = div()
                .id("chat_jump_latest")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .h(px(32.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .border_color(p.line)
                .bg(p.paper_raised)
                .text_color(p.ink)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .cursor_pointer()
                .occlude()
                .shadow(shadow_pop(&p))
                .hover(move |s| s.bg(p.overlay_hover))
                .on_mouse_down(MouseButton::Left, swallow_mouse_down)
                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                    cx.stop_propagation();
                    this.jump_to_latest(cx);
                }))
                .child(widgets::icon(IconName::ArrowDown, p.ink_muted, 14.))
                .child("Jump to latest");
            chat_area = chat_area.child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(bottom_pad + 6.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .with_animation(
                                "chat_jump_latest_in",
                                Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
                                |d: Div, t| d.opacity(t).relative().top(px(6.0 * (1.0 - t))),
                            )
                            .child(jump_btn),
                    ),
            );
        }
        chat_area = chat_area.child(header).child(bottom);

        let Some(open) = open_artifact else {
            return chat_area.into_any_element();
        };

        // Claude-style split: the thread narrows on the left and the artifact
        // panel docks on the right. On narrow panes (< 760px) the panel slides
        // over the thread as a drawer instead of crushing both columns.
        let viewport_w = window.viewport_size().width.as_f32();
        let sidebar_w = if self.sidebar_open { 248.0 } else { 0.0 };
        let maximized = window.is_maximized() || window.is_fullscreen() || window.is_simple_fullscreen();
        let seam = if maximized { 0.0 } else { 5.0 };
        let pane_w = (viewport_w - sidebar_w - 2.0 * seam).max(300.0);
        if pane_w >= 760.0 {
            let panel_w = docked_panel_width(pane_w);
            div()
                .size_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                .bg(p.paper)
                .child(chat_area)
                .child(render_panel(self, &open, panel_w, &p, window, cx))
                .into_any_element()
        } else {
            let panel_w = (pane_w - 12.0).clamp(300.0, 500.0);
            div()
                .size_full()
                .relative()
                .overflow_hidden()
                .bg(p.paper)
                .child(chat_area)
                .child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .right(px(0.))
                        .bottom(px(0.))
                        .flex()
                        .shadow(vec![soft_shadow(&p, 8.0, 30.0, -6.0, 0.24)])
                        .child(render_panel(self, &open, panel_w, &p, window, cx)),
                )
                .into_any_element()
        }
    }

    fn render_todo_panel(&self, chat_key: &str, chat: &UiChat, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let completed = chat.todos.iter().filter(|t| t.status == "completed").count();
        let total = chat.todos.len();
        let all_done = completed == total;
        let active = chat.todos.iter().find(|t| t.status == "in_progress").map(|t| t.content.clone());
        let pref = if self.todo_collapsed_chat.as_deref() == Some(chat_key) { self.todo_collapsed } else { None };
        let collapsed = pref.unwrap_or(all_done);
        let summary = if all_done {
            "All steps done".to_string()
        } else {
            active.unwrap_or_else(|| "Working through the steps".to_string())
        };
        let key_owned = chat_key.to_string();
        let sid = sanitize_id(chat_key);

        let header = div()
            .id(SharedString::from(format!("todo_head_{sid}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .px(px(16.))
            .py(px(10.))
            .rounded(px(16.))
            .cursor_pointer()
            .active(move |s| s.opacity(0.85))
            .hover(move |s| s.bg(p.overlay_hover))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                this.toggle_todo_collapsed(&key_owned, !collapsed, cx);
            }))
            .child(if all_done {
                icon_box(IconName::Check, p.accent, 14.).into_any_element()
            } else {
                icon_box(IconName::LoaderCircle, p.accent, 14.)
                    .with_animation(
                        SharedString::from(format!("todo_spin_{sid}")),
                        Animation::new(Duration::from_millis(900)).repeat_synced().with_easing(ease_in_out).with_max_fps(20.0),
                        |d: Div, t| d.opacity(0.35 + 0.65 * t),
                    )
                    .into_any_element()
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(13.))
                    .text_color(p.ink)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(summary),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .child(format!("{completed} of {total}")),
            )
            .child(widgets::icon(
                if collapsed { IconName::ChevronUp } else { IconName::ChevronDown },
                p.ink_faint,
                14.,
            ));

        let mut card = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .bg(p.paper)
            .shadow(composer_ring(&p, 0.0))
            .child(header);

        if !collapsed {
            let mut list = div()
                .id(SharedString::from(format!("todo_list_{sid}")))
                .flex()
                .flex_col()
                .gap(px(2.))
                .w_full()
                .max_h(px(176.))
                .overflow_y_scroll()
                .border_t_1()
                .border_color(p.line)
                .px(px(8.))
                .py(px(8.));
            for (i, t) in chat.todos.iter().enumerate() {
                let done = t.status == "completed";
                let in_progress = t.status == "in_progress";
                let icon = if done {
                    widgets::icon(IconName::Check, p.accent, 14.)
                } else if in_progress {
                    widgets::icon(IconName::LoaderCircle, p.accent, 14.)
                } else {
                    widgets::icon(IconName::Circle, p.ink_faint, 14.)
                };
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(10.))
                        .w_full()
                        .rounded(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .when(in_progress, move |d| d.bg(p.overlay_hover))
                        .child(div().mt(px(2.)).flex_none().child(icon))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .whitespace_normal()
                                .text_color(if done { p.ink_faint } else { p.ink })
                                .when(done, |d| d.line_through())
                                .child(t.content.clone()),
                        ),
                );
                let _ = i;
            }
            let list = list.with_animation(
                SharedString::from(format!("todo_body_{sid}")),
                Animation::new(Duration::from_millis(200)).with_easing(ease_smooth()),
                |d: Stateful<Div>, t| d.opacity(t),
            );
            card = card.child(list);
        }
        card.into_any_element()
    }

    /// Permission card in the composer slot (upstream ComposerCardShell + PermissionCardBody).
    fn render_permission_card(&self, chat_key: &str, gate: &PendingGate, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let ask = crate::plain::ask(&gate.reason, &gate.tool, gate.input.as_ref());
        let has_instruction = !self.chat_gate_input.read(cx).value().trim().is_empty();

        let title_row = div()
            .text_size(px(13.))
            .line_height(px(20.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .whitespace_normal()
            .child(ask.headline());

        let allow = div()
            .id("gate_allow")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(with_alpha(p.success, 0.30))
            .bg(with_alpha(p.success, 0.10))
            .px(px(12.))
            .py(px(8.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .cursor_pointer()
            .active(move |s| s.opacity(0.85))
            .hover(move |s| s.bg(with_alpha(p.success, 0.20)))
            .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.chat_resolve_gate(true, window, cx)))
            .child(widgets::icon(IconName::CircleCheck, p.success, 16.))
            .child(div().flex_1().child("Allow"));
        let deny = div()
            .id("gate_deny")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(with_alpha(p.error, 0.30))
            .bg(with_alpha(p.error, 0.05))
            .px(px(12.))
            .py(px(8.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .cursor_pointer()
            .active(move |s| s.opacity(0.85))
            .hover(move |s| s.bg(with_alpha(p.error, 0.10)))
            .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.chat_resolve_gate(false, window, cx)))
            .child(widgets::icon(IconName::CircleX, p.error, 16.))
            .child(div().flex_1().child("Don't allow"));

        // Free-text override row: "Tell zWork what to do instead…" + Send.
        let send_btn = div()
            .id("gate_instruction_send")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .bg(p.ink)
            .px(px(10.))
            .py(px(4.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.paper)
            .child("Send")
            .when(has_instruction, move |d| {
                d.cursor_pointer()
                    .active(move |s| s.opacity(0.85))
                    .hover(move |s| s.opacity(0.9))
                    .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.chat_submit_gate_instruction(window, cx)))
            })
            .when(!has_instruction, |d| d.opacity(0.5));
        let other_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .px(px(12.))
            .py(px(8.))
            .child(widgets::icon(IconName::MessageSquarePlus, p.ink_muted, 16.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(Input::new(&self.chat_gate_input).bordered(false).appearance(false).text_size(px(13.)).w_full()),
            )
            .child(send_btn);

        let card = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .shadow(shadow_lift(&p))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(10.))
                    .child(div().mt(px(2.)).flex_none().child(widgets::icon(IconName::ShieldAlert, p.warning, 16.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(title_row)
                            // The exact command or path; a long one scrolls, so nothing is left out.
                            .when(!ask.detail.trim().is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("gate_detail")
                                        .mt(px(6.))
                                        .max_h(px(120.))
                                        .overflow_y_scroll()
                                        .rounded(px(8.))
                                        .bg(p.paper_sunken)
                                        .px(px(10.))
                                        .py(px(6.))
                                        .font_family("Consolas")
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(p.ink_soft)
                                        .whitespace_normal()
                                        .child(crate::plain::keep_paths_whole(&ask.detail)),
                                )
                            }),
                    ),
            )
            .child(div().flex().flex_col().gap(px(6.)).child(allow).child(deny).child(other_row));

        card.with_animation(
            SharedString::from(format!("gate_card_{}", sanitize_id(chat_key))),
            Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
            |d: Div, t| d.opacity(t).relative().top(px(4.0 * (1.0 - t))),
        )
        .into_any_element()
    }

    /// Question card in the composer slot (upstream ComposerCardShell + QuestionCardBody):
    /// question, numbered option rows, and a free-text answer row at the bottom of the same list.
    fn render_question_card(&self, chat_key: &str, q: &PendingQuestion, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let options: Vec<String> = q
            .options
            .iter()
            .filter(|o| {
                let lower = o.to_lowercase();
                !(lower.contains("tell me what to do") || lower.contains("instead") || lower.trim() == "other" || lower.trim() == "other…" || lower.trim() == "other...")
            })
            .cloned()
            .collect();
        let has_other = !self.chat_question_input.read(cx).value().trim().is_empty();

        let mut rows = div().flex().flex_col().gap(px(6.)).w_full();
        for (i, opt) in options.iter().enumerate() {
            let answer = opt.clone();
            let letter = char::from(b'A' + (i as u8).min(25)).to_string();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("q_opt_{i}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper)
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(13.))
                    .text_color(p.ink)
                    .cursor_pointer()
                    .active(move |s| s.opacity(0.85))
                    .hover(move |s| s.bg(p.overlay_hover))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                        this.chat_answer(&answer, window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(20.))
                            .rounded_full()
                            .border_1()
                            .border_color(p.line)
                            .text_size(px(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink_muted)
                            .child(letter),
                    )
                    .child(div().flex_1().min_w(px(0.)).whitespace_normal().child(opt.clone())),
            );
        }

        // Free-text answer row — part of the same list, not a separate view.
        let send_btn = div()
            .id("q_other_send")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .bg(p.ink)
            .px(px(10.))
            .py(px(4.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.paper)
            .child("Send")
            .when(has_other, move |d| {
                d.cursor_pointer()
                    .active(move |s| s.opacity(0.85))
                    .hover(move |s| s.opacity(0.9))
                    .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.chat_submit_question_input(window, cx)))
            })
            .when(!has_other, |d| d.opacity(0.5));
        let other_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .px(px(12.))
            .py(px(8.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.line)
                    .child(widgets::icon(IconName::PenLine, p.ink_muted, 12.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(Input::new(&self.chat_question_input).bordered(false).appearance(false).text_size(px(13.)).w_full()),
            )
            .child(send_btn);
        rows = rows.child(other_row);

        let card = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .shadow(shadow_lift(&p))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .whitespace_normal()
                    .child(q.question.clone()),
            )
            .child(rows);

        card.with_animation(
            SharedString::from(format!("question_card_{}", sanitize_id(chat_key))),
            Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
            |d: Div, t| d.opacity(t).relative().top(px(4.0 * (1.0 - t))),
        )
        .into_any_element()
    }

    // --- Messages ---

    /// Approximate width of an assistant message body in the current layout
    /// (used to size inline artifact previews to the column they sit in).
    fn chat_body_width(&self, window: &Window) -> f32 {
        let viewport_w = window.viewport_size().width.as_f32();
        let sidebar_w = if self.sidebar_open { 248.0 } else { 0.0 };
        let maximized = window.is_maximized() || window.is_fullscreen() || window.is_simple_fullscreen();
        let seam = if maximized { 0.0 } else { 5.0 };
        let pane_w = (viewport_w - sidebar_w - 2.0 * seam).max(300.0);
        let active_chat = self.active_chat_id.as_deref().map(|id| self.resolve_chat_key(id));
        let panel_open = self
            .artifact_open
            .as_ref()
            .is_some_and(|o| active_chat.as_deref() == Some(o.chat_key.as_str()));
        let chat_w = if panel_open && pane_w >= 760.0 {
            let panel_w = docked_panel_width(pane_w);
            pane_w - panel_w
        } else {
            pane_w
        };
        // Message list: max-w-[748px] with 24px horizontal padding; assistant
        // body: 28px avatar + 12px gap, capped at 92% of the row.
        let list_w = (chat_w.min(748.0) - 48.0).max(200.0);
        (list_w - 40.0).min(list_w * 0.92).max(180.0)
    }

    /// Live sub-agent board for one assistant reply: every sub-agent spawned by
    /// `spawn_agent`, grouped under its parent, with status, model, current
    /// step, timing and a collapsible output log. Shared by Chat and Motes.
    pub(crate) fn render_subagents(
        &self,
        chat_key: &str,
        msg_idx: usize,
        subs: &[UiSubagent],
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = *p;
        let running = subs.iter().filter(|s| s.is_running()).count();
        let done = subs.iter().filter(|s| s.status == "done").count();
        let failed = subs.iter().filter(|s| s.status == "error").count();
        let mut bits: Vec<String> = Vec::new();
        if running > 0 {
            bits.push(format!("{running} running"));
        }
        if done > 0 {
            bits.push(format!("{done} done"));
        }
        if failed > 0 {
            bits.push(format!("{failed} failed"));
        }
        let summary = bits.join(" · ");

        // Top-level sub-agents in spawn order, each followed by its children.
        let mut order: Vec<(usize, bool)> = Vec::new();
        let top: Vec<usize> = (0..subs.len())
            .filter(|&i| subs[i].parent_id.is_empty() || !subs.iter().any(|s| s.id == subs[i].parent_id))
            .collect();
        for ti in top {
            order.push((ti, false));
            for ci in 0..subs.len() {
                if subs[ci].parent_id == subs[ti].id {
                    order.push((ci, true));
                }
            }
        }
        for i in 0..subs.len() {
            if !order.iter().any(|(j, _)| *j == i) {
                order.push((i, true));
            }
        }

        let safe_chat = sanitize_id(chat_key);
        let mut col = div().w_full().flex().flex_col().gap(px(7.)).mb(px(12.));
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(2.))
                .child(widgets::icon(IconName::Bot, p.ink_muted, 14.))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink_muted)
                        .child(format!("SUB-AGENTS · {}", subs.len())),
                )
                .when(!summary.is_empty(), |d| {
                    d.child(div().text_size(px(11.)).text_color(p.ink_faint).child(summary.clone()))
                }),
        );

        for (si, nested) in order {
            let sub = &subs[si];
            let is_running = sub.is_running();
            let is_error = sub.status == "error";
            let accent = if is_error {
                p.error
            } else if is_running {
                p.info
            } else {
                p.success
            };
            let border: Hsla = if is_error {
                with_alpha(p.error, 0.35)
            } else if is_running {
                with_alpha(p.info, 0.35)
            } else {
                p.line.into()
            };
            let open = sub.expanded;
            let key_owned = chat_key.to_string();
            let head_id: SharedString = format!("sub_head_{}_{}_{}", safe_chat, msg_idx, si).into();
            let chev = rotating_chevron(
                SharedString::from(format!("sub_chev_{}_{}_{}", safe_chat, msg_idx, si)),
                open,
                p.ink_faint,
                12.,
                window,
                cx,
            );

            let status_el: AnyElement = if is_running {
                div()
                    .flex_none()
                    .mt(px(5.))
                    .size(px(8.))
                    .rounded_full()
                    .bg(accent)
                    .with_animation(
                        SharedString::from(format!("sub_pulse_{}_{}_{}", safe_chat, msg_idx, si)),
                        Animation::new(Duration::from_millis(1100))
                            .repeat_synced()
                            .with_easing(|t| t),
                        |d: Div, t| {
                            let s = (t * std::f32::consts::TAU - std::f32::consts::PI).cos();
                            d.opacity(0.35 + 0.6 * (0.5 - 0.5 * s))
                        },
                    )
                    .into_any_element()
            } else if is_error {
                widgets::icon(IconName::CircleAlert, p.error, 15.)
            } else {
                widgets::icon(IconName::CircleCheck, p.success, 15.)
            };

            let fmt_ms = |ms: u64| -> String {
                if ms < 1000 {
                    format!("{ms}ms")
                } else if ms < 60_000 {
                    format!("{:.1}s", ms as f64 / 1000.0)
                } else {
                    format!("{}m {:02}s", ms / 60_000, (ms % 60_000) / 1000)
                }
            };
            let meta: String = if is_running {
                let elapsed = (chrono::Utc::now().timestamp_millis() - sub.started_at).max(0) as u64;
                let step = sub.activity.trim();
                if step.is_empty() {
                    format!("Working on it · {}", fmt_ms(elapsed))
                } else {
                    format!("{step} · {}", fmt_ms(elapsed))
                }
            } else if is_error {
                let why = sub
                    .error
                    .as_deref()
                    .and_then(|e| e.lines().map(str::trim).find(|l| !l.is_empty()))
                    .map(|e| {
                        let e: String = e.chars().take(160).collect();
                        format!("Failed: {e}")
                    })
                    .unwrap_or_else(|| "Failed".to_string());
                why
            } else {
                let mut parts = vec!["Finished".to_string()];
                if let Some(ms) = sub
                    .duration_ms
                    .or_else(|| sub.finished_at.map(|f| (f - sub.started_at).max(0) as u64))
                {
                    parts.push(format!("in {}", fmt_ms(ms)));
                }
                if let Some(t) = sub.turns {
                    parts.push(format!("{t} step{}", if t == 1 { "" } else { "s" }));
                }
                parts.join(" · ")
            };
            let meta_color = if is_error {
                p.error
            } else if is_running {
                p.info
            } else {
                p.ink_muted
            };

            // One-line result preview on a collapsed, finished sub-agent.
            let preview: Option<String> = if !open && !is_error && !is_running {
                let first = sub
                    .output
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                if first.is_empty() {
                    None
                } else {
                    Some(first.chars().take(170).collect())
                }
            } else {
                None
            };

            let mut text_col = div()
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
                        .min_w(px(0.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(sub.title.clone()),
                        )
                        .when(!sub.model.is_empty(), |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .max_w(px(150.))
                                    .rounded(px(5.))
                                    .px(px(5.))
                                    .py(px(1.))
                                    .bg(p.paper_sunken)
                                    .border_1()
                                    .border_color(p.line_soft)
                                    .text_size(px(10.))
                                    .line_height(px(14.))
                                    .font_family("Consolas")
                                    .text_color(p.ink_muted)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(sub.model.clone()),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .text_color(meta_color)
                        .when(is_running, |d| {
                            d.whitespace_nowrap().overflow_hidden().text_ellipsis()
                        })
                        .when(!is_running, |d| d.whitespace_normal())
                        .child(meta),
                );
            if let Some(pv) = preview {
                text_col = text_col.child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .text_color(p.ink_faint)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(pv),
                );
            }

            let header = div()
                .id(head_id)
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(9.))
                .px(px(11.))
                .py(px(9.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.overlay_hover))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    this.toggle_subagent(&key_owned, msg_idx, si, cx);
                }))
                .child(status_el)
                .child(text_col)
                .child(div().flex_none().mt(px(2.)).child(chev));

            let mut card = div()
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(p.paper_raised)
                .overflow_hidden()
                .child(header);

            if open {
                let mut log = sub.output.trim().to_string();
                if is_running {
                    // Keep only the tail while streaming so the card stays readable.
                    const MAX_RUN_CHARS: usize = 1400;
                    let total = log.chars().count();
                    if total > MAX_RUN_CHARS {
                        let tail: String = log.chars().skip(total - MAX_RUN_CHARS).collect();
                        log = format!("…\n{tail}");
                    }
                }
                let (body_text, body_color) = if is_error {
                    (
                        sub.error
                            .clone()
                            .filter(|e| !e.trim().is_empty())
                            .unwrap_or_else(|| "The sub-agent failed.".to_string()),
                        p.error,
                    )
                } else if log.is_empty() {
                    let text = if is_running {
                        "Waiting for the first output…".to_string()
                    } else if sub.output.trim().is_empty() {
                        "No output.".to_string()
                    } else {
                        log
                    };
                    (text, p.ink_faint)
                } else {
                    (log, p.ink_soft)
                };
                let log_id: SharedString = format!("sub_log_{}_{}_{}", safe_chat, msg_idx, si).into();
                card = card.child(
                    div().w_full().px(px(11.)).pb(px(10.)).child(
                        div()
                            .id(log_id)
                            .w_full()
                            .rounded(px(8.))
                            .bg(p.paper_sunken)
                            .border_1()
                            .border_color(p.line_soft)
                            .px(px(10.))
                            .py(px(8.))
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(body_color)
                            .whitespace_normal()
                            .child(body_text),
                    ),
                );
            }
            let card_el: AnyElement = if nested {
                div().w_full().pl(px(18.)).child(card).into_any_element()
            } else {
                card.into_any_element()
            };
            col = col.child(card_el);
        }
        col.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_message(
        &self,
        chat_key: &str,
        chat: &UiChat,
        idx: usize,
        msg: &UiMessage,
        streaming_here: bool,
        is_last: bool,
        layout: InlineArtifactLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let prefix = format!("md_{}_{}", sanitize_id(chat_key), idx);
        match msg.role {
            Role::User => {
                let time = format_time(msg.created_at);
                let bubble_text = msg.text.trim().to_string();
                let mut inner = div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .max_w(px(525.))
                    .min_w(px(0.));
                // Attached files sit above the bubble, right-aligned like the bubble.
                if !msg.attachments.is_empty() {
                    let mut att_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(8.))
                        .mb(px(6.))
                        .max_w(px(525.));
                    for (ai, att) in msg.attachments.iter().enumerate() {
                        att_row = att_row.child(self.render_attachment_chip(att, &format!("{prefix}_{ai}"), false, cx));
                    }
                    inner = inner.child(att_row);
                }
                // rounded-[20px] bg-state-selected px-4 py-2.5 text-[15px] leading-[1.6] (24px) ink,
                // max-w-[75%] of the 700px column, whitespace-pre-wrap.
                if !bubble_text.is_empty() || msg.attachments.is_empty() {
                    let mut bubble = div()
                        .max_w(px(525.))
                        .min_w(px(0.))
                        .rounded(px(20.))
                        .bg(p.overlay_selected)
                        .px(px(16.))
                        .py(px(10.))
                        .text_size(px(body_px()))
                        .line_height(px(body_px() * 1.6))
                        .text_color(p.ink)
                        .whitespace_normal();
                    // whitespace-pre-wrap equivalent: one row per source line so hard breaks and blank
                    // lines survive even though GPUI's div text only wraps at spaces.
                    for (li, line) in bubble_text.split('\n').enumerate() {
                        bubble = bubble.child(div().min_h(px(body_px() * 1.6)).child(SelectableRichText::new(
                            ElementId::Name(format!("chat_sel_user_{prefix}_{li}").into()),
                            line.to_string(),
                        )));
                    }
                    inner = inner.child(bubble);
                }
                let inner = inner.when(!time.is_empty(), |d| {
                    d.child(
                        div()
                            .mt(px(4.))
                            .text_size(px(11.))
                            .text_color(p.ink_faint)
                            .pr(px(4.))
                            .child(time),
                    )
                });
                // No enter motion: the web app's solo chat doesn't animate your message either
                // (only a group chat's bubbles arrive with `bubble-in`).
                let animated = inner;
                if self.editing_msg.as_ref() == Some(&(chat_key.to_string(), idx)) {
                    let buttons = div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.))
                        .child(widgets::button(
                            SharedString::from(format!("edit_cancel_{prefix}")),
                            "Cancel",
                            widgets::BtnKind::Ghost,
                            &p,
                            false,
                            cx,
                            |this, _w, cx| this.cancel_edit(cx),
                        ))
                        .child(widgets::button(
                            SharedString::from(format!("edit_save_{prefix}")),
                            "Save and send",
                            widgets::BtnKind::Primary,
                            &p,
                            false,
                            cx,
                            |this, window, cx| this.save_edit(window, cx),
                        ));
                    return div()
                        .flex()
                        .flex_row()
                        .w_full()
                        .justify_end()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .w_full()
                                .max_w(px(560.))
                                .child(widgets::textarea_box(&p, &self.edit_input, true))
                                .child(buttons),
                        )
                        .into_any_element();
                }
                let hovered = self.hover_msg.as_ref() == Some(&(chat_key.to_string(), idx));
                let can_edit = hovered && !streaming_here;
                let edit_key = chat_key.to_string();
                let edit_btn = message_action_button(
                    format!("edit_msg_{prefix}").into(),
                    format!("msgact.{prefix}.edit"),
                    IconName::Pencil,
                    false,
                    "Edit",
                    &p,
                    window,
                    cx,
                    move |this, _ev: &ClickEvent, window, cx| this.start_edit(&edit_key, idx, window, cx),
                );
                let key_hover = chat_key.to_string();
                div()
                    .id(SharedString::from(format!("msgrow_{prefix}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .w_full()
                    .justify_end()
                    .on_hover(cx.listener(move |this, hovered: &bool, _w, cx| {
                        this.set_hover_msg(&key_hover, idx, *hovered, cx);
                    }))
                    .child(div().opacity(if can_edit { 1.0 } else { 0.0 }).child(edit_btn))
                    .child(animated)
                    .into_any_element()
            }
            Role::Assistant => {
                let has_process = !msg.thinking.trim().is_empty() || !msg.tools.is_empty() || !msg.subagents.is_empty();
                let text_trimmed = msg.text.trim();
                let working_placeholder = msg.streaming && text_trimmed.is_empty() && !has_process;
                // While `create_artifact` is streaming its arguments the reply
                // shows a live-building canvas instead of the thinking label /
                // process panel (ChatGPT-style "watch it being made").
                let building = if msg.streaming { msg.artifact_build.as_ref() } else { None };
                // Give a fresh reply a short grace period before showing any
                // thinking placeholder / reasoning panel: quick answers (or a
                // fast first token) render straight away and "thinking" never
                // flashes or counts as a visible step.
                let reveal_ready = msg
                    .stream_started
                    .map(|t| t.elapsed().as_millis() as u64 >= crate::app::THINKING_REVEAL_MS)
                    .unwrap_or(true);
                if msg.streaming && text_trimmed.is_empty() && building.is_none() && !reveal_ready {
                    return div().into_any_element();
                }

                // 28px assistant avatar: the globe for the whole life of a reply — it
                // fades/rises in while thinking, keeps spinning as the answer streams,
                // then settles (cross-fading out of the spin) onto its resting frame.
                let waiting = msg.streaming && text_trimmed.is_empty();
                let settling = self
                    .globe_linger
                    .as_ref()
                    .is_some_and(|(k, i, _)| k == chat_key && *i == idx);
                let orb: AnyElement = if let Some(member) = self.group_reply_avatar(chat, idx) {
                    member
                } else if waiting {
                    thinking_logo::entering(&p)
                } else if msg.streaming {
                    thinking_logo::live(&p)
                } else if settling {
                    div()
                        .relative()
                        .flex()
                        .flex_none()
                        .size(px(28.))
                        .child(thinking_logo::resting(&p).with_animation(
                            SharedString::from(format!("logo_settle_{prefix}")),
                            Animation::new(Duration::from_millis(320)).with_easing(ease_out_soft()),
                            |d: Div, t| d.opacity(t),
                        ))
                        .child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .left(px(0.))
                                .flex()
                                .child(thinking_logo::exit(&p)),
                        )
                        .into_any_element()
                } else {
                    thinking_logo::resting(&p).into_any_element()
                };

                // Working placeholder: orb + shimmering label (upstream WorkingLabel).
                if working_placeholder && building.is_none() {
                    let status = chat
                        .status
                        .clone()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("thinking"));
                    let label = status.unwrap_or_else(|| {
                        let step = (chrono::Utc::now().timestamp_millis() / 5000).max(0) as usize;
                        WORKING_WORDS[step % WORKING_WORDS.len()].to_string()
                    });
                    let label_shimmer = div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label)
                        .with_animation(
                            SharedString::from(format!("work_label_{prefix}")),
                            Animation::new(Duration::from_millis(2400))
                                .repeat_synced()
                                .with_easing(|d| d)
                                .with_max_fps(24.0),
                            move |d: Div, t| d.text_color(shimmer_color(&p, t)),
                        );
                    let label_el = div().child(label_shimmer).with_animation(
                        SharedString::from(format!("work_label_in_{prefix}")),
                        Animation::new(Duration::from_millis(380)).with_easing(ease_out_soft()),
                        |d: Div, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
                    );
                    return div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(12.))
                        .w_full()
                        .child(orb)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .max_w(relative(0.92))
                                .self_center()
                                .child(label_el),
                        )
                        .into_any_element();
                }

                // Body: min-w-0 flex-1 max-w-[min(92%,660px)] with 15px / 26px base text.
                let mut body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .max_w(relative(0.92))
                    .text_size(px(15.))
                    .line_height(px(26.))
                    .text_color(p.ink);

                // Process panel: collapsed summary (mb-2.5) above the message; auto-expanded while working.
                if has_process && building.is_none() {
                    body = body.child(self.render_process_panel(chat_key, idx, msg, &prefix, None, window, cx).mb(px(10.)));
                }

                // Sub-agent board: live status, steps and output for every
                // sub-agent this reply handed work to.
                if !msg.subagents.is_empty() {
                    body = body.child(self.render_subagents(
                        chat_key,
                        idx,
                        &msg.subagents,
                        &p,
                        window,
                        cx,
                    ));
                }

                // Answer body: plain text with an inline blinking caret while streaming
                // (no per-token markdown parse, like upstream's TypewriterText), markdown once settled.
                if !text_trimmed.is_empty() {
                    // Markdown mixed with artifact cards: explicit DOCUMENT blocks and
                    // substantial fenced code render as artifacts that open in the
                    // right-hand panel; ordinary prose stays markdown.
                    body = body.child(render_message_body(
                        self,
                        chat_key,
                        idx,
                        msg.streaming,
                        &msg.text,
                        layout,
                        &p,
                        &prefix,
                        window,
                        cx,
                    ));
                }

                // Files and pictures this reply made.
                if let Some(files) = self.render_files(msg, &p, &prefix, cx) {
                    body = body.child(files);
                }

                // Live-building artifact canvas (streaming create_artifact args).
                if let Some(draft) = building {
                    body = body.child(render_artifact_building(
                        self, chat_key, idx, draft, layout, &p, window, cx,
                    ));
                }

                // The words have stopped and no step shows its own progress.
                if let Some(line) = Some(msg).filter(|_| !text_trimmed.is_empty()).and_then(|m| crate::model::quiet_line(m.quiet_secs())) {
                    body = body.child(div().mt(px(6.)).text_size(px(13.)).line_height(px(20.)).text_color(p.ink_muted).child(line));
                }

                // Inline error card: rounded-lg error tint + AlertCircle 16.
                // The newest reply's error is above the message box already, with Retry.
                if let Some(err) = msg.error.as_ref().filter(|_| !(is_last && chat.error.is_some())) {
                    body = body.child(
                        div()
                            .mt(px(8.))
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(8.))
                            .w_full()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(error_border(&p))
                            .bg(error_bg(&p))
                            .px(px(12.))
                            .py(px(8.))
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(error_text(&p))
                            .child(div().mt(px(1.)).flex_none().child(widgets::icon(IconName::CircleAlert, p.error, 16.)))
                            .child(div().flex_1().min_w(px(0.)).whitespace_normal().child(err.clone())),
                    );
                }

                // Action row: mt-1, IconButton sm (28px, icon 14): Copy (Check feedback), Regenerate,
                // timestamp ml-auto, usage caption. Hidden until hover unless resolvedModel is known.
                if !msg.streaming && !text_trimmed.is_empty() {
                    let copy_key = format!("msg:{chat_key}:{idx}");
                    let copied = self.copied_key() == Some(copy_key.as_str());
                    let copy_id: SharedString = format!("copy_msg_{}_{}", sanitize_id(chat_key), idx).into();
                    let copy_text = msg.text.clone();
                    let key_for_copy = copy_key.clone();
                    let mut actions = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.))
                        .mt(px(4.))
                        .child(message_action_button(
                            copy_id,
                            format!("msgact.{prefix}.copy"),
                            if copied { IconName::Check } else { IconName::Copy },
                            false,
                            if copied { "Copied" } else { "Copy" },
                            &p,
                            window,
                            cx,
                            move |this, _ev: &ClickEvent, _w, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                                this.copy_feedback(&key_for_copy, cx);
                            },
                        ));
                    // Regenerate: re-sends the last user message through the retry path (latest reply only).
                    if is_last && !streaming_here {
                        if last_user_text(chat).is_some() {
                            let regen_key = chat_key.to_string();
                            let regen_id: SharedString = format!("regen_msg_{}_{}", sanitize_id(chat_key), idx).into();
                            actions = actions.child(message_action_button(
                                regen_id,
                                format!("msgact.{prefix}.regen"),
                                IconName::RefreshCcw,
                                false,
                                "Regenerate",
                                &p,
                                window,
                                cx,
                                move |this, _ev: &ClickEvent, window, cx| {
                                    this.regenerate_reply(&regen_key, idx, window, cx);
                                },
                            ));
                        }
                    }
                    // Fork from here: copies the conversation up to this reply into a new chat.
                    let fork_id: SharedString = format!("fork_msg_{}_{}", sanitize_id(chat_key), idx).into();
                    let fork_chat_key = chat_key.to_string();
                    let fork_msg_id = msg.id.clone();
                    actions = actions.child(message_action_button(
                        fork_id,
                        format!("msgact.{prefix}.fork"),
                        IconName::GitFork,
                        false,
                        "Fork from here",
                        &p,
                        window,
                        cx,
                        move |this, _ev: &ClickEvent, _w, cx| {
                            this.fork_from_message(&fork_chat_key, idx, &fork_msg_id, cx);
                        },
                    ));
                    // Add to Home: turns the latest finished reply into a Home widget via a follow-up ask.
                    let prev_is_home_ask = idx > 0
                        && chat
                            .messages
                            .get(idx - 1)
                            .is_some_and(|m| m.text.trim() == ADD_TO_HOME_ASK);
                    if is_last && !streaming_here && !self.prefs.plan_mode && !prev_is_home_ask {
                        let home_id: SharedString = format!("home_msg_{}_{}", sanitize_id(chat_key), idx).into();
                        actions = actions.child(message_action_button(
                            home_id,
                            format!("msgact.{prefix}.home"),
                            IconName::LayoutDashboard,
                            false,
                            "Add to Home",
                            &p,
                            window,
                            cx,
                            move |this, _ev: &ClickEvent, window, cx| {
                                this.send_prompt(ADD_TO_HOME_ASK, window, cx);
                            },
                        ));
                    }
                    // Bad response: flags the reply and lights up the thumb.
                    let is_bad = msg.feedback.as_deref() == Some("bad");
                    let bad_id: SharedString = format!("bad_msg_{}_{}", sanitize_id(chat_key), idx).into();
                    let bad_chat_key = chat_key.to_string();
                    let bad_msg_id = msg.id.clone();
                    actions = actions.child(message_action_button(
                        bad_id,
                        format!("msgact.{prefix}.bad"),
                        IconName::ThumbsDown,
                        is_bad,
                        if is_bad { "Feedback logged" } else { "Bad response" },
                        &p,
                        window,
                        cx,
                        move |this, _ev: &ClickEvent, _w, cx| {
                            this.flag_bad_response(&bad_chat_key, idx, &bad_msg_id, cx);
                        },
                    ));
                    actions = actions.child(div().flex_1());
                    let time = format_time(msg.created_at);
                    if !time.is_empty() {
                        actions = actions.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.ink_muted)
                                .whitespace_nowrap()
                                .child(time),
                        );
                    }
                    let usage_text = msg.usage.as_ref().map(format_usage_fields).unwrap_or_default();
                    if !usage_text.is_empty() {
                        actions = actions.child(
                            div()
                                .ml(px(6.))
                                .text_size(px(11.))
                                .font_family("Consolas")
                                .text_color(p.ink_faint)
                                .whitespace_nowrap()
                                .child(usage_text),
                        );
                    }
                    let always_visible = msg.meta.is_some();
                    let hovered = self.hover_msg.as_ref() == Some(&(chat_key.to_string(), idx));
                    let actions_el: AnyElement = if always_visible {
                        actions.into_any_element()
                    } else if hovered {
                        actions
                            .with_animation(
                                SharedString::from(format!("{prefix}_actions_in")),
                                Animation::new(Duration::from_millis(140)).with_easing(ease_out_soft()),
                                |d: Div, t| d.opacity(t),
                            )
                            .into_any_element()
                    } else {
                        actions.opacity(0.0).into_any_element()
                    };
                    body = body.child(actions_el);
                }

                let row_id: SharedString = format!("msgrow_{prefix}").into();
                let key_hover = chat_key.to_string();
                div()
                    .id(row_id)
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(12.))
                    .w_full()
                    .on_hover(cx.listener(move |this, hovered: &bool, _w, cx| {
                        this.set_hover_msg(&key_hover, idx, *hovered, cx);
                    }))
                    .child(orb)
                    .child(body)
                    .into_any_element()
            }
            Role::System => div()
                .w_full()
                .text_center()
                .text_size(px(12.))
                .text_color(p.ink_faint)
                .child(msg.text.clone())
                .into_any_element(),
        }
    }

    /// The reply's thinking and steps behind a "Thought · 3 steps" toggle, open while it works.
    /// `group` is whether a group member is still writing it: those stay folded and only the
    /// toggle's status shimmers (React's `compact`); a group reply is never marked streaming.
    pub(crate) fn render_process_panel(&self, chat_key: &str, idx: usize, msg: &UiMessage, prefix: &str, group: Option<bool>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let text_trimmed = msg.text.trim();
        let streaming = group.unwrap_or(msg.streaming);
        let auto_open = group.is_none() && streaming && text_trimmed.is_empty();
        let process_expanded = if msg.tools_manual { msg.tools_open } else { auto_open };
        let steps = msg.tools.len();
        let has_thinking = !msg.thinking.trim().is_empty();
        let latest_tool_running = msg.tools.last().is_some_and(|t| !t.done);
        // Live while the newest process entry is still growing and no answer text exists yet.
        let is_active = streaming
            && text_trimmed.is_empty()
            && (latest_tool_running || (msg.tools.is_empty() && has_thinking));

        let summary = if is_active {
            if latest_tool_running {
                let t = msg.tools.last().expect("running tool");
                let l = if t.label.trim().is_empty() { t.name.trim() } else { t.label.trim() };
                format!("{l}…")
            } else {
                "Thinking…".to_string()
            }
        } else {
            let mut bits: Vec<String> = Vec::new();
            if has_thinking {
                bits.push("Thought".to_string());
            }
            if steps > 0 {
                bits.push(format!("{steps} step{}", if steps == 1 { "" } else { "s" }));
            }
            if !msg.subagents.is_empty() {
                let n = msg.subagents.len();
                bits.push(format!("{n} sub-agent{}", if n == 1 { "" } else { "s" }));
            }
            if bits.is_empty() {
                "Process".to_string()
            } else {
                bits.join(" · ")
            }
        };

        let proc_id: SharedString = format!("proc_{}_{}", sanitize_id(chat_key), idx).into();
        let key_owned = chat_key.to_string();
        let chev = rotating_chevron(
            SharedString::from(format!("proc_chev_{}_{}", sanitize_id(chat_key), idx)),
            process_expanded,
            p.ink_faint,
            12.,
            window,
            cx,
        );
        let label_text = div()
            .min_w(px(0.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .text_ellipsis();
        let label_el: AnyElement = if is_active {
            label_text
                .child(summary)
                .with_animation(
                    SharedString::from(format!("proc_shimmer_{prefix}")),
                    Animation::new(Duration::from_millis(2400))
                        .repeat_synced()
                        .with_easing(|d| d)
                        .with_max_fps(24.0),
                    move |d: Div, t| d.text_color(shimmer_color(&p, t)),
                )
                .into_any_element()
        } else {
            label_text.child(summary).into_any_element()
        };

        // press flex max-w-full items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[12px]
        // font-medium text-ink-faint hover:text-ink-muted hover:bg-state-hover
        let toggle = div()
            .id(proc_id)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .max_w(relative(1.0))
            .px(px(6.))
            .py(px(2.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(p.ink_faint)
            .active(move |s| s.opacity(0.75))
            .hover(move |s| s.bg(p.overlay_hover).text_color(p.ink_muted))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                this.toggle_process(&key_owned, idx, cx);
            }))
            .child(chev)
            .child(label_el);
        let mut panel_col = div().flex().flex_col().items_start().w_full().child(toggle);

        if process_expanded {
            // Expanded list: mt-1.5 space-y-1.5.
            let mut proc = div().flex().flex_col().w_full().gap(px(6.)).mt(px(6.));
            if has_thinking {
                // Thinking block (no nested accordion): border-l-2 border-line pl-3
                // text-[13px] italic leading-[1.6] text-ink-faint.
                let tbody = div()
                    .pl(px(12.))
                    .border_l_2()
                    .border_color(p.line)
                    .text_size(px(13.))
                    .line_height(px(20.8))
                    .italic()
                    .text_color(p.ink_faint)
                    .whitespace_normal()
                    .child(msg.thinking.trim().to_string());
                if is_active && msg.tools.is_empty() {
                    proc = proc.child(
                        tbody
                            .with_animation(
                                SharedString::from(format!("think_shimmer_{prefix}")),
                                Animation::new(Duration::from_millis(2400))
                                    .repeat_synced()
                                    .with_easing(|d| d)
                                    .with_max_fps(24.0),
                                move |d: Div, t| d.text_color(shimmer_color(&p, t)),
                            )
                            .into_any_element(),
                    );
                } else {
                    proc = proc.child(tbody);
                }
            }
            for (ti, tool) in msg.tools.iter().enumerate() {
                proc = proc.child(self.render_tool(chat_key, idx, ti, tool, window, cx));
            }
            // fold-in 300ms cubic-bezier(0.22,1,0.36,1)
            let fold_id: SharedString = format!("proc_fold_{}_{}_open", sanitize_id(chat_key), idx).into();
            let proc = proc.with_animation(
                fold_id,
                Animation::new(Duration::from_millis(300)).with_easing(ease_smooth()),
                |d: Div, t| d.opacity(t).relative().top(px(-5.0 * (1.0 - t))),
            );
            panel_col = panel_col.child(proc);
        }
        panel_col
    }

    /// Tool-call accordion (upstream ToolCallAccordion): compact bordered row with state
    /// colours (default / permission gate / error), status icon, rotating chevron, and a
    /// 300ms ease-smooth revealed body with INPUT / OUTPUT pre blocks and an optional action card.
    fn render_tool(&self, chat_key: &str, msg_idx: usize, tool_idx: usize, tool: &UiTool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let label_raw = if tool.label.trim().is_empty() { tool.name.trim() } else { tool.label.trim() };
        let running = !tool.done;
        let errored = tool.done && !tool.ok;
        let has_gate = tool.pending_gate.is_some();
        let input_text = tool
            .input
            .as_ref()
            .filter(|v| !v.is_null())
            .map(|v| {
                // create_artifact carries the whole artifact body; show a short
                // preview in the process accordion instead of rendering tens of
                // thousands of characters (the real content is on the card).
                if tool.name == "create_artifact" {
                    let mut trimmed = v.clone();
                    if let Some(obj) = trimmed.as_object_mut() {
                        if let Some(content) = obj.get("content").and_then(Value::as_str) {
                            let total = content.chars().count();
                            let preview: String = content.chars().take(360).collect();
                            let suffix = if total > 360 { "…" } else { "" };
                            obj.insert("content".into(), Value::String(format!("{preview}{suffix}  [{total} chars total]")));
                        }
                    }
                    serde_json::to_string_pretty(&trimmed).unwrap_or_default()
                } else {
                    serde_json::to_string_pretty(v).unwrap_or_default()
                }
            })
            .filter(|s| !s.trim().is_empty());
        let result_text = tool.result.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let card = tool.card.clone();
        let clickable = result_text.is_some() || input_text.is_some() || card.is_some() || has_gate;
        let label = if running { format!("{label_raw}…") } else { label_raw.to_string() };
        let sid = sanitize_id(chat_key);

        let (row_border, row_bg, row_text, hover_bg, hover_text): (Hsla, Hsla, Rgba, Hsla, Rgba) = if has_gate {
            (with_alpha(p.warning, 0.20), with_alpha(p.warning, 0.05), p.warning_text(), with_alpha(p.warning, 0.10), p.warning_text())
        } else if errored {
            (with_alpha(p.error, 0.20), with_alpha(p.error, 0.05), p.error, with_alpha(p.error, 0.10), p.error)
        } else {
            (p.line.into(), p.paper_sunken.into(), p.ink_muted, p.paper.into(), p.ink)
        };

        // Rotate the chevron before `cx` is moved into the click-listener closure below.
        let chev = if clickable {
            Some(rotating_chevron(
                SharedString::from(format!("tool_chev_{sid}_{msg_idx}_{tool_idx}")),
                tool.expanded,
                p.ink_faint,
                12.,
                window,
                cx,
            ))
        } else {
            None
        };
        // How far the detail is open: 300ms ease-smooth both ways, as React's max-height + opacity.
        // Closing keeps the detail mounted until this reaches 0.
        let fold_id: SharedString = format!("tool_fold_{sid}_{msg_idx}_{tool_idx}").into();
        let open_t: f32 = window.with_id(fold_id, |w| {
            crate::ui::motion::tween_value("t", if tool.expanded && clickable { 1. } else { 0. }, crate::ui::motion::smooth(Duration::from_millis(300)), w, cx)
        });

        // press flex w-full items-center gap-2 rounded-lg border px-2.5 py-1.5 text-left text-[13px]
        let id: SharedString = format!("tool_{sid}_{msg_idx}_{tool_idx}").into();
        let key_owned = chat_key.to_string();
        let mut head = div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(row_border)
            .bg(row_bg)
            .px(px(10.))
            .py(px(6.))
            .text_size(px(13.))
            .text_color(row_text)
            .when(clickable, move |d| {
                d.cursor_pointer()
                    .active(move |s| s.opacity(0.85))
                    .hover(move |s| s.bg(hover_bg).text_color(hover_text))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.toggle_tool(&key_owned, msg_idx, tool_idx, cx);
                    }))
            })
            .child(widgets::icon(tool_icon(tool), row_text, 14.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            );
        if running {
            head = head.child(
                icon_box(IconName::LoaderCircle, row_text, 12.).with_animation(
                    SharedString::from(format!("toolspin_{sid}_{msg_idx}_{tool_idx}")),
                    Animation::new(Duration::from_millis(900)).repeat_synced().with_easing(ease_in_out).with_max_fps(20.0),
                    |d: Div, t| d.opacity(0.35 + 0.65 * t),
                ),
            );
        } else if tool.ok {
            head = head.child(widgets::icon(IconName::CircleCheck, if has_gate { p.warning } else { p.success }, 14.));
        } else {
            head = head.child(widgets::icon(IconName::CircleX, p.error, 14.));
        }
        if let Some(chev) = chev {
            head = head.child(chev);
        }

        let mut row = div().flex().flex_col().w_full().child(head);

        if open_t > 0. && clickable {
            let mut detail = div().flex().flex_col().gap(px(8.)).w_full().mt(px(4.)).text_size(px(12.));
            if has_gate {
                detail = detail.child(
                    div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(with_alpha(p.warning, 0.20))
                        .bg(with_alpha(p.warning, 0.05))
                        .px(px(12.))
                        .py(px(8.))
                        .text_size(px(11.5))
                        .line_height(px(18.5))
                        .text_color(p.ink_muted)
                        .whitespace_normal()
                        .child("This step waits for your OK. Answer below."),
                );
            }
            if let Some(input) = input_text {
                let input_key: SharedString = format!("tool_in_{sid}_{msg_idx}_{tool_idx}").into();
                detail = detail.child(tool_pre_block("INPUT", input, &p, input_key, true));
            }
            if let Some(result) = result_text {
                let total_chars = result.chars().count();
                let shown = if total_chars > 4000 {
                    let mut out: String = result.chars().take(4000).collect();
                    out.push_str(&format!("\n… ({} more chars)", total_chars - 4000));
                    out
                } else {
                    result
                };
                let output_key: SharedString = format!("tool_out_{sid}_{msg_idx}_{tool_idx}").into();
                detail = detail.child(tool_pre_block("OUTPUT", shown, &p, output_key, false));
            }
            if let Some(card_value) = card {
                let title = card_value
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("Action")
                    .to_string();
                let body = card_value
                    .get("body")
                    .or_else(|| card_value.get("text"))
                    .or_else(|| card_value.get("description"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                detail = detail.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.paper_raised)
                        .px(px(12.))
                        .py(px(10.))
                        .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child(title))
                        .when(!body.is_empty(), |d| {
                            d.child(div().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_muted).whitespace_normal().child(body))
                        }),
                );
            }
            // Height-to-auto is not available on GPUI boxes → opacity + a 4px rise.
            row = row.child(detail.opacity(open_t).relative().top(px(-4.0 * (1.0 - open_t))));
        }
        row.into_any_element()
    }

    // --- Composer ---

    /// One attached file, as in AttachmentChip.tsx: a picture shows as a thumbnail,
    /// any other file as its name, type and size. In the composer it has an X on hover.
    pub(crate) fn render_attachment_chip(&self, att: &UiAttachment, key: &str, composer: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let busy = att.path.is_empty();
        let group = SharedString::from(format!("att_{key}"));
        let mut wrap = div().relative().flex_none().group(group.clone());
        if att.kind == "image" && std::path::Path::new(&att.path).is_file() {
            let picture = img(PathBuf::from(&att.path)).object_fit(ObjectFit::Cover);
            // In a message a click shows it full size (React's AttachmentChip opens the Lightbox).
            let (path, name) = (PathBuf::from(&att.path), att.name.clone());
            wrap = wrap.child(
                (if composer {
                    div().id(SharedString::from(format!("att_pic_{key}")))
                } else {
                    crate::ui::page::clickable(SharedString::from(format!("att_pic_{key}")), format!("View {name}"), &p, cx, move |this, window, cx| {
                        this.open_lightbox(path.clone(), name.clone(), Some(name.clone()), window, cx)
                    })
                })
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper_sunken)
                    .overflow_hidden()
                    .child(
                        // The picture clips its own corners: a parent only clips to a rectangle.
                        if composer { picture.size(px(56.)) } else { picture.h(px(112.)).min_w(px(56.)).max_w(px(220.)) }.rounded(px(11.)),
                    ),
            );
        } else {
            let ext = att.name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default();
            let detail = if busy {
                "Uploading…".to_string()
            } else {
                let parts = [ext.to_uppercase(), attachment_size_label(att.size)];
                parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
            };
            let icon = match ext.to_ascii_lowercase().as_str() {
                "csv" | "tsv" | "xlsx" | "xls" | "ods" | "numbers" => IconName::FileSpreadsheet,
                _ => IconName::FileText,
            };
            wrap = wrap.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(56.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper_raised)
                    .pl(px(8.))
                    .pr(px(14.))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(40.))
                            .rounded(px(8.))
                            .bg(p.paper_sunken)
                            .child(widgets::icon(icon, p.ink_muted, 16.)),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .max_w(px(180.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .child(att.name.clone()),
                            )
                            .when(!detail.is_empty(), |d| {
                                d.child(div().truncate().text_size(px(11.)).text_color(p.ink_faint).child(detail))
                            }),
                    ),
            );
        }
        if composer {
            let id = att.id.clone();
            wrap = wrap.child(
                div()
                    .id(SharedString::from(format!("attach_x_{}", att.id)))
                    .absolute()
                    .top(px(-6.))
                    .right(px(-6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.paper)
                    .bg(p.ink)
                    .cursor_pointer()
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.attachments.retain(|x| x.id != id);
                        cx.notify();
                    }))
                    .child(widgets::icon(IconName::X, p.paper, 12.)),
            );
        }
        wrap.into_any_element()
    }

    pub(crate) fn render_composer(&self, window: &mut Window, cx: &mut Context<Self>, landing: bool) -> AnyElement {
        let p = self.palette;
        let focused = {
            let state = self.composer.read(cx);
            gpui_kit::Focusable::focus_handle(state, cx).is_focused(window)
        };
        let key = self.active_chat_id.as_deref().map(|id| self.resolve_chat_key(id));
        let chat = if landing { None } else { key.as_ref().and_then(|k| self.chats.get(k)) };
        let streaming_here = !landing && key.as_deref().is_some_and(|k| self.is_chat_streaming(k));
        let has_text = !self.composer.read(cx).value().trim().is_empty() || !self.attachments.is_empty();
        let pressed = |k: &str| self.pressed_btn.as_deref() == Some(k);
        let (listening, writing) = self.composer_voice();
        let voice_active = listening || writing;
        let compact = {
            let panel_open = !landing && self.artifact_open.as_ref().is_some_and(|o| Some(o.chat_key.as_str()) == key.as_deref());
            self.chat_compact(window, panel_open)
        };

        let mut outer = div().flex().flex_col().w_full();

        let mut card = div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(16.))
            .bg(p.paper)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _w, cx| {
                this.attach_paths(paths.paths().to_vec(), cx);
            }));

        // Queued messages waiting against the live run (chips above the draft).
        if let Some(chat) = chat {
            if !chat.queued.is_empty() {
                let mut chips = div().flex().flex_row().flex_wrap().items_center().gap(px(6.)).px(px(20.)).pt(px(12.));
                for (i, item) in chat.queued.iter().enumerate() {
                    let kind = item.get("kind").and_then(Value::as_str).unwrap_or("follow_up");
                    let kind_label = match kind {
                        "steer" => "Steer",
                        "follow_up" => "Queued",
                        "next_run" => "Next run",
                        "write" => "Write",
                        _ => "Queued",
                    };
                    let text = item
                        .get("text")
                        .and_then(Value::as_str)
                        .or_else(|| item.get("message").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_string();
                    let entry_id = item.get("entry_id").and_then(Value::as_str).unwrap_or_default().to_string();
                    let chat_key = chat.id.clone();
                    let chip = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .max_w(px(280.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.line)
                        .bg(with_alpha(p.ink, 0.05))
                        .py(px(4.))
                        .px(px(10.))
                        .text_size(px(12.))
                        .text_color(p.ink_muted)
                        .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(p.ink_soft).child(kind_label))
                        .child(div().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child(text))
                        .child(
                            div()
                                .id(SharedString::from(format!("queue_chip_x_{i}")))
                                .flex()
                                .flex_none()
                                .items_center()
                                .cursor_pointer()
                                .rounded_full()
                                .p(px(2.))
                                .hover(move |s| s.bg(p.overlay_hover))
                                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                                    this.cancel_queued(&chat_key, entry_id.clone(), cx);
                                }))
                                .child(widgets::icon(IconName::X, p.ink_faint, 12.)),
                        )
                        .with_animation(
                            SharedString::from(format!("queue_chip_{i}")),
                            Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
                            |d: Div, t| d.opacity(t).relative().top(px(2.0 * (1.0 - t))),
                        );
                    chips = chips.child(chip);
                }
                card = card.child(chips);
            }
        }

        // Attached files, removable; "Uploading…" until the upload finishes.
        if !self.attachments.is_empty() {
            let mut chips = div().flex().flex_wrap().gap(px(8.)).px(px(16.)).pt(px(12.));
            for a in &self.attachments {
                chips = chips.child(self.render_attachment_chip(&a.shown(), &a.id, true, cx));
            }
            card = card.child(chips);
        }

        // Textarea: text 15px / leading 25px, placeholder ink-faint, px-5 pt-4 pb-2.
        // The wrapper takes Up/Down/Enter/Tab/Esc while the slash or @name menu
        // is open (before the textarea handles them) and anchors the menu above.
        let mut textarea_box = crate::ui::views::mention::composer_menu_keys(div(), cx)
            .relative()
            .w_full()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(8.))
            .child(
                Textarea::new(&self.composer)
                    .on_paste({
                        // A copied picture or copied files become attachments, like dropping them.
                        let root = cx.entity().downgrade();
                        move |item, _window, cx| {
                            let files = crate::attach::pasted_files(item);
                            !files.is_empty() && root.update(cx, |this, cx| this.attach_paths(files, cx)).is_ok()
                        }
                    })
                    .bordered(false)
                    .appearance(false)
                    .text_size(px(15.))
                    .line_height(px(25.))
                    .p(px(0.))
                    .w_full(),
            );
        textarea_box = textarea_box.child(crate::ui::views::mention::measure_box()).children(self.render_mention_menu(cx));
        if self.slash_open && !self.slash_matches.is_empty() {
            textarea_box = textarea_box.child(self.render_slash_menu(window, cx));
        }
        card = card.child(textarea_box);

        // --- Bottom-left cluster: attach (+ tooltip), security preset, crew ---

        // Attach: IconButton md ghost — 32×32 rounded-lg (8px), Plus 16, ink-muted → ink.
        let attach_feel = RowFeel::new("composer.attach", window, cx);
        let attach_fx = attach_feel.sample(window, cx);
        let attach_fg = mix(p.ink_muted, p.ink, attach_fx.hover).to_rgb();
        let attach_bg = mix_hsla(with_alpha(p.ink, 0.0), with_alpha(p.ink, 0.05), attach_fx.hover);
        let attach_btn = div()
            .id("composer_attach")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded(px(8.))
            .bg(attach_bg)
            .text_color(attach_fg)
            .opacity(attach_fx.press_opacity())
            .cursor_pointer()
            .on_hover(attach_feel.on_hover())
            .on_mouse_down(MouseButton::Left, attach_feel.on_down())
            .on_mouse_up(MouseButton::Left, attach_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, attach_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                this.choose_attachments(cx);
            }))
            .child(widgets::icon(IconName::Plus, attach_fg, 16.));
        let mut attach_wrap = div().relative().flex().flex_none().items_center().child(attach_btn);
        if attach_fx.hovered {
            attach_wrap = attach_wrap.child(
                div()
                    .absolute()
                    .bottom(px(38.))
                    .left(px(0.))
                    .right(px(0.))
                    .flex()
                    .justify_center()
                    .child(tooltip_pill("chat_tooltip_attach", "Attach file", &p)),
            );
        }

        // Security preset trigger (MENU_TRIGGER): h-8 rounded-lg px-2 gap-1.5 12.5 medium ink-soft;
        // open → bg-ink/5 text-ink; chevron rotates 180° while open.
        let preset_icon = self.preset_icon();
        let preset_label = self.preset_label();
        let preset_open = self.preset_menu_open;
        let preset_feel = RowFeel::new("composer.preset", window, cx);
        let preset_fx = preset_feel.sample(window, cx);
        let preset_bg = ghost_trigger_bg(&p, preset_fx, preset_open);
        let preset_fg = ghost_trigger_fg(&p, preset_fx, preset_open);
        let preset_trigger = div()
            .id("composer_preset")
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(32.))
            .px(px(8.))
            .rounded(px(8.))
            .bg(preset_bg)
            .text_color(preset_fg)
            .opacity(preset_fx.press_opacity())
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .cursor_pointer()
            .on_hover(preset_feel.on_hover())
            .on_mouse_down(MouseButton::Left, preset_feel.on_down())
            .on_mouse_up(MouseButton::Left, preset_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, preset_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.composer_toggle_menu("preset", cx)))
            .child(widgets::icon(preset_icon, p.ink_muted, 16.))
            .when(!compact, |d| d.child(preset_label))
            .child(rotating_chevron(
                "composer_preset_chev".into(),
                preset_open,
                p.ink_muted,
                14.,
                window,
                cx,
            ));

        // Crew trigger: Bot + "Crew" (or the chosen member's name) + rotating chevron.
        let crew_open = self.crew_menu_open;
        let crew_feel = RowFeel::new("composer.crew", window, cx);
        let crew_fx = crew_feel.sample(window, cx);
        let crew_bg = ghost_trigger_bg(&p, crew_fx, crew_open);
        let crew_fg = ghost_trigger_fg(&p, crew_fx, crew_open);
        let crew_member = self.crew_selected_id.as_ref().and_then(|id| {
            self.crew_members
                .iter()
                .find(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()))
                .cloned()
        });
        let crew_label: String = crew_member
            .as_ref()
            .and_then(|m| m.get("name").and_then(Value::as_str))
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("Crew")
            .to_string();
        let crew_icon: AnyElement = match &crew_member {
            Some(_) => {
                let initial = crew_label
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "C".into());
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(16.))
                    .rounded_full()
                    .bg(p.line_strong)
                    .text_size(px(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .child(initial)
                    .into_any_element()
            }
            None => widgets::icon(IconName::Bot, p.ink_muted, 16.),
        };
        let crew_trigger = div()
            .id("composer_crew")
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(32.))
            .px(px(8.))
            .rounded(px(8.))
            .bg(crew_bg)
            .text_color(crew_fg)
            .opacity(crew_fx.press_opacity())
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .cursor_pointer()
            .on_hover(crew_feel.on_hover())
            .on_mouse_down(MouseButton::Left, crew_feel.on_down())
            .on_mouse_up(MouseButton::Left, crew_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, crew_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.composer_toggle_menu("crew", cx)))
            .child(crew_icon)
            .child(crew_label)
            .child(rotating_chevron(
                "composer_crew_chev".into(),
                crew_open,
                p.ink_muted,
                14.,
                window,
                cx,
            ));

        // --- Model trigger (right cluster) ---
        // MENU_TRIGGER min-w-0 shrink: model name + chevron; effort lives in its own button.
        let model_label = self.composer_model_display_name();
        let model_brand = self.composer_model_brand();
        let model_open = self.show_model_picker;
        let model_feel = RowFeel::new("composer.model", window, cx);
        let model_fx = model_feel.sample(window, cx);
        let model_bg = ghost_trigger_bg(&p, model_fx, model_open);
        let model_trigger = div()
            .id("composer_model")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .h(px(32.))
            .px(px(8.))
            .rounded(px(8.))
            .min_w(px(0.))
            .border_1()
            .border_color(if model_open {
                with_alpha(p.ink, 0.16)
            } else {
                with_alpha(p.ink, 0.0)
            })
            .bg(model_bg)
            .when(model_open, |d| {
                d.shadow(vec![BoxShadow::new(px(0.), px(0.), with_alpha(p.accent, 0.16))
                    .blur_radius(px(0.5))
                    .spread_radius(px(1.5))])
            })
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .opacity(model_fx.press_opacity())
            .cursor_pointer()
            .on_hover(model_feel.on_hover())
            .on_mouse_down(MouseButton::Left, model_feel.on_down())
            .on_mouse_up(MouseButton::Left, model_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, model_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.composer_toggle_menu("model", cx)))
            .when_some(model_brand, |d, b| d.child(widgets::provider_icon(b, &p, 14.)))
            .child(
                div()
                    .min_w(px(0.))
                    .max_w(px(160.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child(model_label),
            )
            .child(rotating_chevron(
                "composer_model_chev".into(),
                model_open,
                p.ink_muted,
                14.,
                window,
                cx,
            ));

        // --- Thinking (effort) trigger: its own button next to the model button ---
        let effort_open = self.effort_menu_open;
        let effort_ultra = self.prefs.effort == "max";
        let effort_tint = ultra_purple(&p);
        let effort_feel = RowFeel::new("composer.effort", window, cx);
        let effort_fx = effort_feel.sample(window, cx);
        let effort_bg = ghost_trigger_bg(&p, effort_fx, effort_open);
        let effort_fg = ghost_trigger_fg(&p, effort_fx, effort_open);
        let effort_name = if effort_ultra { "Ultra" } else { effort_label(&self.prefs.effort) };
        let effort_icon_color = if effort_ultra { effort_tint } else { p.ink_muted };
        let effort_text_color: Hsla = if effort_ultra { effort_tint.into() } else { effort_fg };
        let effort_trigger = div()
            .id("composer_effort")
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(32.))
            .px(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(if effort_open {
                with_alpha(p.ink, 0.16)
            } else {
                with_alpha(p.ink, 0.0)
            })
            .bg(effort_bg)
            .when(effort_open, |d| {
                d.shadow(vec![BoxShadow::new(px(0.), px(0.), with_alpha(p.accent, 0.16))
                    .blur_radius(px(0.5))
                    .spread_radius(px(1.5))])
            })
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .opacity(effort_fx.press_opacity())
            .cursor_pointer()
            .on_hover(effort_feel.on_hover())
            .on_mouse_down(MouseButton::Left, effort_feel.on_down())
            .on_mouse_up(MouseButton::Left, effort_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, effort_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.composer_toggle_menu("effort", cx)))
            .child(widgets::icon(IconName::Brain, effort_icon_color, 14.))
            .when(!compact, |d| d.child(animated_effort_label("composer", effort_name, effort_text_color)))
            .child(rotating_chevron(
                "composer_effort_chev".into(),
                effort_open,
                p.ink_muted,
                12.,
                window,
                cx,
            ));

        // --- Right cluster actions: mic (+ tooltip) / Done pill while listening, send / stop ---
        let mic_feel = RowFeel::new("composer.mic", window, cx);
        let mic_fx = mic_feel.sample(window, cx);
        let mic_fg = mix(p.ink_muted, p.ink, mic_fx.hover).to_rgb();
        let mic_bg = mix_hsla(with_alpha(p.ink, 0.0), with_alpha(p.ink, 0.05), mic_fx.hover);
        let mic_btn = div()
            .id("composer_mic")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(32.))
            .rounded(px(8.))
            .bg(mic_bg)
            .text_color(mic_fg)
            .opacity(mic_fx.press_opacity())
            .cursor_pointer()
            .on_hover(mic_feel.on_hover())
            .on_mouse_down(MouseButton::Left, mic_feel.on_down())
            .on_mouse_up(MouseButton::Left, mic_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, mic_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.composer_toggle_voice(window, cx)))
            .child(widgets::icon(IconName::Mic, mic_fg, 16.));
        let mic_menu_open = self.mic_menu_open && !voice_active;
        let choose_feel = RowFeel::new("composer.mic_choose", window, cx);
        let choose_fx = choose_feel.sample(window, cx);
        let choose_bg: Hsla = if mic_menu_open {
            p.overlay_selected.into()
        } else {
            mix_hsla(with_alpha(p.ink, 0.0), with_alpha(p.ink, 0.05), choose_fx.hover)
        };
        let choose_fg: Rgba = if mic_menu_open {
            p.ink
        } else {
            mix_hsla(p.ink_muted.into(), p.ink.into(), choose_fx.hover).to_rgb()
        };
        let choose_btn = div()
            .id("composer_mic_choose")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(18.))
            .h(px(32.))
            .rounded(px(6.))
            .bg(choose_bg)
            .text_color(choose_fg)
            .opacity(choose_fx.press_opacity())
            .cursor_pointer()
            .on_hover(choose_feel.on_hover())
            .on_mouse_down(MouseButton::Left, choose_feel.on_down())
            .on_mouse_up(MouseButton::Left, choose_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, choose_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.composer_toggle_mic_menu(cx)))
            .child(widgets::icon(IconName::ChevronDown, choose_fg, 12.));
        let mic_controls = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(1.))
            .child(mic_btn)
            .child(choose_btn);
        let mut mic_wrap = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down)
            .child(mic_controls);
        if mic_fx.hovered {
            mic_wrap = mic_wrap.child(
                div()
                    .absolute()
                    .bottom(px(38.))
                    .right(px(0.))
                    .flex()
                    .justify_end()
                    .child(tooltip_pill(
                        "chat_tooltip_mic",
                        "Dictate: tap to start, tap Done to stop. Arrow picks the microphone.",
                        &p,
                    )),
            );
        }
        if mic_menu_open {
            mic_wrap = mic_wrap.child(if self.composer_on_top() { lift_menu(self.render_mic_menu(true, window, cx)) } else { self.render_mic_menu(false, window, cx) });
        }

        // "Done" pill shown while listening (replaces the mic button; send circle stays).
        // Once recording stops it becomes a disabled "Writing…" pill during transcription.
        let done_feel = RowFeel::new("composer.voice_done", window, cx);
        let done_fx = done_feel.sample(window, cx);
        let done_bg = if writing {
            p.paper_sunken.into()
        } else {
            mix(p.paper_sunken, p.paper_soft, done_fx.hover)
        };
        let done_fg = if writing { p.ink_muted } else { p.ink };
        let done_btn = div()
            .id("composer_voice_done")
            .flex()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(32.))
            .px(px(12.))
            .rounded_full()
            .border_1()
            .border_color(p.line)
            .bg(done_bg)
            .shadow_sm()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(done_fg)
            .whitespace_nowrap()
            .opacity(done_fx.press_opacity())
            .when(!writing, |d| d.cursor_pointer())
            .on_hover(done_feel.on_hover())
            .on_mouse_down(MouseButton::Left, done_feel.on_down())
            .on_mouse_up(MouseButton::Left, done_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, done_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _window, cx| {
                if this.voice_listening {
                    this.stop_dictation(cx);
                }
            }))
            .child(if writing { "Writing…" } else { "Done" });

        let action_btn: AnyElement = if streaming_here {
            let stop_visual = div()
                .id("composer_stop")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(32.))
                .rounded_full()
                .bg(p.paper_sunken)
                .text_color(p.ink)
                .cursor_pointer()
                .active(move |s| s.opacity(0.8))
                .hover(move |s| s.bg(p.overlay_hover))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _ev: &MouseDownEvent, _w, cx| this.begin_press("stop", cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _ev: &MouseUpEvent, _w, cx| this.end_press("stop", cx)))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _ev: &MouseUpEvent, _w, cx| this.end_press("stop", cx)))
                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.stop_stream(cx)))
                .child(widgets::icon(IconName::Square, p.ink, 12.));
            let stop = fixed_box(32.0, pressable_circle("composer_stop_press", pressed("stop"), 32.0, stop_visual));
            // With text typed, offer to hold it until this reply ends (Enter
            // still sends it into the running reply now).
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .when(has_text, |d| {
                    d.child(
                        div()
                            .id("composer_follow_up")
                            .flex()
                            .flex_none()
                            .items_center()
                            .h(px(32.))
                            .px(px(12.))
                            .rounded_full()
                            .border_1()
                            .border_color(p.line)
                            .bg(p.paper_sunken)
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .active(move |s| s.opacity(0.8))
                            .hover(move |s| s.bg(p.overlay_hover))
                            .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.queue_follow_up(window, cx)))
                            .child("After this"),
                    )
                })
                .child(stop)
                .into_any_element()
        } else {
            let bg: Hsla = if has_text { p.ink.into() } else { with_alpha(p.ink, 0.07) };
            let fg: Rgba = if has_text { p.paper } else { p.ink_faint };
            let send_btn: AnyElement = if has_text {
                let v = div()
                    .id("composer_send")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(32.))
                    .rounded_full()
                    .bg(bg)
                    .text_color(fg)
                    .cursor_pointer()
                    .active(move |s| s.opacity(0.82))
                    .hover(move |s| s.opacity(0.9))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _ev: &MouseDownEvent, _w, cx| this.begin_press("send", cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _ev: &MouseUpEvent, _w, cx| this.end_press("send", cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _ev: &MouseUpEvent, _w, cx| this.end_press("send", cx)))
                    .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| this.send_message(window, cx)))
                    .child(widgets::icon(IconName::ArrowUp, fg, 16.));
                fixed_box(32.0, pressable_circle("composer_send_press", pressed("send"), 32.0, v)).into_any_element()
            } else {
                let v = div()
                    .id("composer_send")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(32.))
                    .rounded_full()
                    .bg(bg)
                    .text_color(fg)
                    .child(widgets::icon(IconName::ArrowUp, fg, 16.));
                fixed_box(32.0, pressable_circle("composer_send_press", false, 32.0, v)).into_any_element()
            };
            send_btn
        };

        // Menus are anchored absolute to their triggers (no layout push when opened). On a
        // project's page the box sits at the top, so its menus open downward.
        let below = self.composer_on_top();
        let lift = |m: AnyElement| if below { lift_menu(m) } else { m };
        let preset_menu_el: Option<AnyElement> = if preset_open {
            Some(lift(self.render_preset_menu(below, window, cx)))
        } else {
            None
        };
        let crew_menu_el: Option<AnyElement> = if crew_open {
            Some(lift(self.render_crew_menu(below, window, cx)))
        } else {
            None
        };
        let model_menu_el: Option<AnyElement> = if model_open {
            Some(lift(self.render_model_picker(below, window, cx)))
        } else {
            None
        };
        let effort_menu_el: Option<AnyElement> = if effort_open {
            Some(lift(self.render_effort_menu(below, window, cx)))
        } else {
            None
        };

        let preset_wrap = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down)
            .child(preset_trigger)
            .when_some(preset_menu_el, |d, m| d.child(m));
        let crew_wrap = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down)
            .child(crew_trigger)
            .when_some(crew_menu_el, |d, m| d.child(m));
        let model_wrap = div()
            .relative()
            .flex()
            .items_center()
            .min_w(px(0.))
            .on_mouse_down(MouseButton::Left, swallow_mouse_down)
            .child(model_trigger)
            .when_some(model_menu_el, |d, m| d.child(m));
        let effort_wrap = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down)
            .child(effort_trigger)
            .when_some(effort_menu_el, |d, m| d.child(m));

        let left_cluster = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .min_w(px(0.))
            .child(attach_wrap)
            .child(preset_wrap)
            .child(crew_wrap);
        let right_cluster = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .min_w(px(0.))
            // First, so nothing slides under the pointer when it goes.
            .children(self.render_group_stop(cx).filter(|_| !streaming_here))
            .child(model_wrap)
            .child(effort_wrap)
            .when(voice_active, |d| d.child(done_btn))
            .when(!voice_active, |d| d.child(mic_wrap))
            .child(action_btn);

        // Bottom row: px-2.5 pb-2.5 pt-1.
        card = card.child(
            div()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .w_full()
                .px(px(10.))
                .pb(px(10.))
                .pt(px(4.))
                .child(left_cluster)
                .child(right_cluster),
        );

        // Voice aura around the card's edge: the shader layer is mounted while
        // listening and kept for ~300ms after stop so it fades both ways.
        if self.voice_glow && !self.voice_into_mote {
            let fading_out = !listening;
            card = card.child(voice_aura::layer(p.is_dark, fading_out));
        }

        // Focus ring: hairline ring → accent-tinted 1.5px ring. While listening the
        // voice aura owns the edge, so the focus ring steps aside. The animation
        // wrapper is always mounted (never toggled structurally): adding/removing
        // an ancestor element id between mouse-down and mouse-up would change the
        // composer buttons' element-id paths and drop their pending clicks.
        let ring_on = focused && !listening;
        let card_el: AnyElement = card
            .shadow(composer_ring(&p, 0.0))
            .with_animation(
                "composer_focus_ring",
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_soft()),
                move |d: Div, t| d.shadow(composer_ring(&p, if ring_on { t } else { 0.0 })),
            )
            .into_any_element();
        outer = outer.child(card_el);
        if let Some(note) = self.voice_note.clone().filter(|n| !n.is_empty() && !self.voice_into_mote) {
            outer = outer.child(
                div()
                    .w_full()
                    .px(px(8.))
                    .pt(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(p.ink_muted)
                    .whitespace_normal()
                    .child(note),
            );
        }
        outer.into_any_element()
    }

    /// `/` completion menu: default prompt templates, `/sort-my-chats`, and
    /// sidecar commands/skills. Anchored above the textarea inside the composer
    /// card; Up/Down move, Enter/Tab select, Esc closes.
    fn render_slash_menu(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let items = self.slash_matches.clone();
        let active = self.slash_index.min(items.len().saturating_sub(1));
        let mut list = div()
            .id("slash_menu_list")
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(286.))
            .overflow_y_scroll()
            .py(px(4.));
        for (i, item) in items.into_iter().enumerate() {
            let is_active = i == active;
            let trigger = item.trigger.clone();
            let title = item.title.clone();
            let desc = item.description.clone();
            let kind = item.kind;
            let icon = if trigger == "sort-my-chats" {
                IconName::FolderOpen
            } else {
                match kind {
                    SlashKind::Template => IconName::Sparkles,
                    SlashKind::Skill => IconName::WandSparkles,
                    SlashKind::Builtin => IconName::FolderOpen,
                    SlashKind::Command => IconName::SquareTerminal,
                }
            };
            let mut title_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .min_w(px(0.))
                .child(
                    div()
                        .min_w(px(0.))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(title),
                );
            if matches!(kind, SlashKind::Template | SlashKind::Builtin) {
                title_row = title_row.child(
                    div()
                        .flex()
                        .flex_none()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.paper)
                        .px(px(5.))
                        .font_family("Consolas")
                        .text_size(px(10.5))
                        .line_height(px(16.))
                        .text_color(p.ink_muted)
                        .child(format!("/{trigger}")),
                );
            } else {
                title_row = title_row.child(
                    div()
                        .flex_none()
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink_faint)
                        .child(kind.label().to_uppercase()),
                );
            }
            let row = div()
                .id(SharedString::from(format!("slash_item_{i}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(9.))
                .w_full()
                .px(px(8.))
                .py(px(6.))
                .when(is_active, |d| d.bg(p.overlay_selected))
                .when(!is_active, move |d| d.hover(move |s| s.bg(p.overlay_hover)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
                    this.slash_index = i;
                    this.slash_accept(window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(26.))
                        .rounded(px(7.))
                        .bg(if is_active { p.paper } else { p.paper_sunken })
                        .border_1()
                        .border_color(p.line_soft)
                        .child(widgets::icon(icon, if is_active { p.ink } else { p.ink_muted }, 14.)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(1.))
                        .child(title_row)
                        .when(!desc.is_empty(), |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .text_size(px(11.5))
                                    .line_height(px(16.))
                                    .text_color(p.ink_muted)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(desc),
                            )
                        }),
                )
                .when(is_active, |d| d.child(widgets::icon(IconName::CornerDownLeft, p.ink_faint, 13.)));
            list = list.child(row);
        }

        div()
            .id("slash_menu")
            .absolute()
            .left(px(8.))
            .right(px(8.))
            .bottom(relative(1.0))
            .pb(px(8.))
            // Keep clicks inside the menu from bubbling to the pane's
            // dismiss-on-mousedown handler.
            .on_mouse_down(MouseButton::Left, |_ev: &MouseDownEvent, _w: &mut Window, cx: &mut App| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper_raised)
                    .shadow(shadow_pop(&p))
                    .overflow_hidden()
                    .child(list)
                    .with_animation(
                        "slash_menu_in",
                        Animation::new(Duration::from_millis(160)).with_easing(ease_out_soft()),
                        |d: Div, t| d.opacity(t).relative().top(px(4.0 * (1.0 - t))),
                    ),
            )
            .into_any_element()
    }

    /// On a project's page the box sits at the top of the page, so its menus open downward.
    fn composer_on_top(&self) -> bool {
        self.view == View::Projects && self.active_project.is_some()
    }

    fn render_preset_menu(&self, below: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let items: [(&str, IconName, &str, &str); 4] = [
            ("ask", IconName::Hand, "Ask before changes", "Checks with you before changing anything."),
            ("edit", IconName::ShieldCheck, "Edit automatically", "Changes files without asking. Still asks before anything risky."),
            ("plan", IconName::NotebookPen, "Plan first", "Suggests a plan and changes nothing."),
            ("full", IconName::ShieldAlert, "Full access", "Never asks, even before deleting. Use with care."),
        ];
        let current = self.prefs.mode();
        // One highlight slides between the rows (React's GlideGroup); the rows wrap, so they're measured.
        let glide = crate::ui::motion::Glide::new("composer.preset.glide", window, cx);
        let hl = glide.highlight(|i| glide.measured(i).0, None, |i| glide.measured(i).1, &p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.));
        let mut panel = div()
            .id("preset_menu_panel")
            .relative()
            .on_hover(glide.leave())
            .child(glide.probe_root())
            .child(hl)
            .flex()
            .flex_col()
            .w(px(256.))
            .p(px(4.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow(shadow_pop(&p));
        for (i, (key, icon, label, desc)) in items.into_iter().enumerate() {
            let active = key == current;
            let choose = key.to_string();
            let feel = RowFeel::new(format!("preset.row.{key}"), window, cx);
            let fx = feel.sample(window, cx);
            // The sliding highlight shows the hover; the chosen row keeps its own tint.
            let bg: Hsla = if active { with_alpha(p.ink, 0.05) } else { with_alpha(p.ink, 0.0) };
            let fg: Hsla = if active {
                p.ink.into()
            } else {
                mix_hsla(p.ink_soft.into(), p.ink.into(), fx.hover)
            };
            panel = panel.child(
                div()
                    .id(SharedString::from(format!("preset_opt_{key}")))
                    .relative()
                    .child(glide.probe(i))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(10.))
                    .w_full()
                    .rounded(px(8.))
                    .px(px(10.))
                    .py(px(8.))
                    .bg(bg)
                    .text_color(fg)
                    .opacity(fx.press_opacity())
                    .cursor_pointer()
                    .on_hover(feel.on_hover_with(glide.enter(i)))
                    .on_mouse_down(MouseButton::Left, feel.on_down())
                    .on_mouse_up(MouseButton::Left, feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, feel.on_up())
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.set_preset(&choose, cx)))
                    .child(
                        div()
                            .mt(px(2.))
                            .flex_none()
                            .child(widgets::icon(icon, if active { p.ink } else { p.ink_muted }, 16.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).child(label))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(p.ink_muted)
                                    .whitespace_normal()
                                    .child(desc),
                            ),
                    ),
            );
        }
        let wrap = div()
            .absolute()
            .left(px(0.))
            .w(px(256.))
            .occlude()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down);
        let wrap = if below { wrap.top(relative(1.0)).pt(px(8.)) } else { wrap.bottom(relative(1.0)).pb(px(8.)) };
        let dy = if below { -4.0 } else { 4.0 };
        wrap.child(panel.with_animation(
            "preset_menu_in",
            Animation::new(Duration::from_millis(260)).with_easing(ease_snap()),
            move |d, t| d.opacity(t).relative().top(px(dy * (1.0 - t))),
        ))
        .into_any_element()
    }

    fn render_crew_menu(&self, below: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let selected_id = self.crew_selected_id.clone().filter(|s| !s.is_empty());
        let members = self.crew_members.clone();
        // One highlight slides between the rows (React's GlideGroup); rows are measured.
        let glide = crate::ui::motion::Glide::new("composer.crew.glide", window, cx);
        let hl = glide.highlight(|i| glide.measured(i).0, None, |i| glide.measured(i).1, &p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.));
        let mut panel = div()
            .id("crew_menu_panel")
            .relative()
            .on_hover(glide.leave())
            .child(glide.probe_root())
            .child(hl)
            .flex()
            .flex_col()
            .w(px(256.))
            .p(px(4.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow(shadow_pop(&p));

        // "No crew member" (checked when no member is chosen).
        let none_selected = selected_id.is_none();
        let feel = RowFeel::new("crew.row.none", window, cx);
        let fx = feel.sample(window, cx);
        let mut none_row = div()
            .id("crew_opt_none")
            .relative()
            .child(glide.probe(0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .w_full()
            .min_h(px(40.))
            .rounded(px(8.))
            .px(px(8.))
            .py(px(6.))
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .opacity(fx.press_opacity())
            .cursor_pointer()
            .on_hover(feel.on_hover_with(glide.enter(0)))
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.composer_select_crew(None, cx)))
            .child(widgets::icon(IconName::Bot, p.ink_muted, 16.))
            .child(div().flex_1().min_w(px(0.)).whitespace_nowrap().text_ellipsis().child("No crew member"));
        if none_selected {
            none_row = none_row.child(widgets::icon(IconName::Check, p.ink, 16.));
        }
        panel = panel.child(none_row);

        for (i, m) in members.iter().enumerate() {
            let id_s = m.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = m.get("name").and_then(Value::as_str).unwrap_or(&id_s).to_string();
            let is_sel = selected_id.as_deref() == Some(id_s.as_str());
            let feel = RowFeel::new(format!("crew.row.{i}"), window, cx);
            let fx = feel.sample(window, cx);
            let initial = name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "C".into());
            let choose = id_s.clone();
            let mut row = div()
                .id(SharedString::from(format!("crew_opt_{i}")))
                .relative()
                .child(glide.probe(i + 1))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .w_full()
                .min_h(px(40.))
                .rounded(px(8.))
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .opacity(fx.press_opacity())
                .cursor_pointer()
                .on_hover(feel.on_hover_with(glide.enter(i + 1)))
                .on_mouse_down(MouseButton::Left, feel.on_down())
                .on_mouse_up(MouseButton::Left, feel.on_up())
                .on_mouse_up_out(MouseButton::Left, feel.on_up())
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    this.composer_select_crew(Some(choose.clone()), cx)
                }))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .rounded_full()
                        .bg(p.paper_sunken)
                        .border_1()
                        .border_color(p.line)
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child(initial),
                )
                .child(div().min_w(px(0.)).flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name));
            if is_sel {
                row = row.child(widgets::icon(IconName::Check, p.ink, 16.));
            }
            panel = panel.child(row);
        }
        if members.is_empty() {
            panel = panel.child(
                div()
                    .px(px(8.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(p.ink_muted)
                    .whitespace_normal()
                    .child("Add a member to give this chat a reusable job and app limits."),
            );
        }
        panel = panel.child(div().flex_none().my(px(4.)).h(px(1.)).bg(p.line));

        let mfeel = RowFeel::new("crew.row.manage", window, cx);
        let mfx = mfeel.sample(window, cx);
        let mi = members.len() + 1;
        panel = panel.child(
            div()
                .id("crew_manage")
                .relative()
                .child(glide.probe(mi))
                .flex()
                .flex_row()
                .items_center()
                .w_full()
                .min_h(px(40.))
                .rounded(px(8.))
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .opacity(mfx.press_opacity())
                .cursor_pointer()
                .on_hover(mfeel.on_hover_with(glide.enter(mi)))
                .on_mouse_down(MouseButton::Left, mfeel.on_down())
                .on_mouse_up(MouseButton::Left, mfeel.on_up())
                .on_mouse_up_out(MouseButton::Left, mfeel.on_up())
                .on_click(cx.listener(|this, _ev: &ClickEvent, window, cx| {
                    this.crew_menu_open = false;
                    this.open_view(View::Crew, window, cx);
                }))
                .child("Manage crew"),
        );

        let wrap = div()
            .absolute()
            .left(px(0.))
            .w(px(256.))
            .occlude()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down);
        let wrap = if below { wrap.top(relative(1.0)).pt(px(8.)) } else { wrap.bottom(relative(1.0)).pb(px(8.)) };
        let dy = if below { -4.0 } else { 4.0 };
        wrap.child(panel.with_animation(
            "crew_menu_in",
            Animation::new(Duration::from_millis(260)).with_easing(ease_snap()),
            move |d: Stateful<Div>, t| d.opacity(t).relative().top(px(dy * (1.0 - t))),
        ))
        .into_any_element()
    }

    fn render_mic_menu(&self, below: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let selected = self.prefs.microphone.clone();
        // One highlight slides between the rows (React's GlideGroup); rows are measured.
        let glide = crate::ui::motion::Glide::new("composer.mic.glide", window, cx);
        let hl = glide.highlight(|i| glide.measured(i).0, None, |i| glide.measured(i).1, &p, window, cx).left(px(4.)).right(px(4.)).rounded(px(8.));
        let mut panel = div()
            .id("mic_menu_panel")
            .relative()
            .on_hover(glide.leave())
            .child(glide.probe_root())
            .child(hl)
            .flex()
            .flex_col()
            .w(px(300.))
            .p(px(4.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow(shadow_pop(&p));
        panel = panel.child(
            div()
                .px(px(8.))
                .pt(px(6.))
                .pb(px(4.))
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink_faint)
                .child("Microphone"),
        );
        struct MicRow {
            value: Option<String>,
            label: String,
            sub: String,
            selected: bool,
        }
        let mut rows = vec![MicRow {
            value: None,
            label: "System default".into(),
            sub: self.mic_default_name.clone().unwrap_or_default(),
            selected: selected.is_empty(),
        }];
        for name in &self.mic_devices {
            rows.push(MicRow {
                value: Some(name.clone()),
                label: name.clone(),
                sub: String::new(),
                selected: selected == *name,
            });
        }
        for (i, entry) in rows.into_iter().enumerate() {
            let feel = RowFeel::new(format!("mic.row.{i}"), window, cx);
            let fx = feel.sample(window, cx);
            let choose = entry.value.clone();
            let mut row = div()
                .id(SharedString::from(format!("mic_opt_{i}")))
                .relative()
                .child(glide.probe(i))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .w_full()
                .min_h(px(38.))
                .rounded(px(8.))
                .px(px(8.))
                .py(px(6.))
                .opacity(fx.press_opacity())
                .cursor_pointer()
                .on_hover(feel.on_hover_with(glide.enter(i)))
                .on_mouse_down(MouseButton::Left, feel.on_down())
                .on_mouse_up(MouseButton::Left, feel.on_up())
                .on_mouse_up_out(MouseButton::Left, feel.on_up())
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    this.composer_select_microphone(choose.clone(), cx)
                }))
                .child(widgets::icon(
                    IconName::Mic,
                    if entry.selected { p.ink } else { p.ink_muted },
                    16.,
                ));
            let mut col = div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(entry.label),
                );
            if !entry.sub.is_empty() {
                col = col.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.ink_faint)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(entry.sub),
                );
            }
            row = row.child(col);
            if entry.selected {
                row = row.child(widgets::icon(IconName::Check, p.ink, 16.));
            }
            panel = panel.child(row);
        }
        if self.mic_devices.is_empty() {
            panel = panel.child(
                div()
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(8.))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(p.ink_muted)
                    .whitespace_normal()
                    .child("No microphones found. Plug one in and reopen this menu."),
            );
        }
        let wrap = div()
            .absolute()
            .right(px(0.))
            .w(px(300.))
            .occlude()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down);
        let wrap = if below {
            wrap.top(relative(1.0)).pt(px(8.))
        } else {
            wrap.bottom(relative(1.0)).pb(px(8.))
        };
        let dy = if below { -4.0 } else { 4.0 };
        wrap.child(panel.with_animation(
            "mic_menu_in",
            Animation::new(Duration::from_millis(260)).with_easing(ease_snap()),
            move |d: Stateful<Div>, t| d.opacity(t).relative().top(px(dy * (1.0 - t))),
        ))
        .into_any_element()
    }

    /// Dedicated "Connect your model" window: direct connections, model picker,
    /// effort and web search in one centered dialog so the composer menu stays short.
    pub(crate) fn render_model_connect_modal(
        &self,
        pane_left: f32,
        seam: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let vh = f32::from(window.viewport_size().height);
        let backdrop = div()
            .id("model_connect_backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .bg(black().opacity(0.42))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| this.close_model_connect(cx)),
            );
        let close_x = div()
            .id("model_connect_close")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.close_model_connect(cx)))
            .child(widgets::icon(IconName::X, p.ink_muted, 15.));

        let mut body = div()
            .id("model_connect_scroll")
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .px(px(18.))
            .pt(px(14.))
            .pb(px(16.))
            .overflow_y_scroll()
            .max_h(px((vh - 250.0).max(240.)));

        let section_label = |text: &'static str| -> Div {
            div()
                .px(px(2.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink_faint)
                .child(text)
        };

        // Direct connections.
        let direct = self.providers.get("direct").cloned().unwrap_or(Value::Null);
        let direct_rows: [(&str, &str, &str, &str); 3] = [
            ("claude", "claude", "Claude Code", "claude auth login"),
            ("codex", "openai", "Codex", "codex login"),
            ("opencode", "opencode", "OpenCode", "opencode auth login"),
        ];
        let mut direct_card = div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line_soft)
            .bg(p.paper)
            .overflow_hidden();
        for (di, (key, brand, title, cmd)) in direct_rows.iter().enumerate() {
            let info = direct.get(*key).cloned().unwrap_or(Value::Null);
            let connected = info.get("connected").and_then(Value::as_bool).unwrap_or(false);
            let installed = info.get("installed").and_then(Value::as_bool).unwrap_or(false);
            let models_n = info.get("models").and_then(Value::as_u64).unwrap_or(0);
            let sub = if connected {
                match *key {
                    "claude" => "Your Claude Code sign-in on this computer.".to_string(),
                    "codex" => "Your ChatGPT sign-in through Codex.".to_string(),
                    _ => format!("{} models from your OpenCode sign-in.", models_n),
                }
            } else if installed {
                format!("Run {} in a terminal to connect.", cmd)
            } else {
                format!("Install it and run {} in a terminal.", cmd)
            };
            let status = div()
                .flex()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .rounded_full()
                .px(px(7.))
                .py(px(2.5))
                .bg(if connected {
                    with_alpha(p.success, 0.12)
                } else {
                    with_alpha(p.ink, 0.05)
                })
                .child(
                    div()
                        .size(px(5.))
                        .rounded_full()
                        .bg(if connected { p.success } else { p.ink_faint }),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if connected { p.success } else { p.ink_faint })
                        .child(if connected { "Connected" } else { "Not connected" }),
                );
            let row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .w_full()
                .px(px(12.))
                .py(px(9.))
                .when(di > 0, |d| d.border_t_1().border_color(p.line_soft))
                .child(widgets::provider_icon(*brand, &p, 17.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child(*title),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(15.))
                                .text_color(p.ink_muted)
                                .whitespace_normal()
                                .child(sub),
                        ),
                )
                .child(status);
            direct_card = direct_card.child(row);
        }
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .w_full()
                .child(section_label("Direct connections"))
                .child(direct_card),
        );

        // Models, grouped by provider so the provider name isn't repeated on
        // every row (and compact rows keep the list scannable).
        let models = self.models();
        let hosted_ids = ["zwork-auto", "zwork-free", "zwork-apex"];
        let mut groups: Vec<(String, Option<&'static str>, Vec<Value>)> = Vec::new();
        let hosted_models: Vec<Value> = hosted_ids
            .iter()
            .filter_map(|id| {
                models
                    .iter()
                    .find(|m| m.get("id").and_then(Value::as_str) == Some(*id))
                    .cloned()
            })
            .collect();
        if !hosted_models.is_empty() {
            groups.push(("zWork".to_string(), None, hosted_models));
        }
        let mut by_cred: Vec<(String, Vec<Value>)> = Vec::new();
        for m in &models {
            let id = m.get("id").and_then(Value::as_str).unwrap_or("");
            if hosted_ids.contains(&id) {
                continue;
            }
            let cred = m.get("credential").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(slot) = by_cred.iter_mut().find(|(c, _)| *c == cred) {
                slot.1.push(m.clone());
            } else {
                by_cred.push((cred, vec![m.clone()]));
            }
        }
        for (cred, list) in by_cred {
            let label = list
                .first()
                .and_then(|m| m.get("subtitle").and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| credential_label(&cred));
            let first = list.first();
            let brand = first.and_then(|m| {
                let id = m.get("id").and_then(Value::as_str).unwrap_or("");
                widgets::model_brand(id, &cred)
            });
            groups.push((label, brand, list));
        }

        let mut models_col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w_full()
            .child(section_label("Models"));
        if models.is_empty() {
            models_col = models_col.child(
                div()
                    .w_full()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.line_soft)
                    .bg(p.paper)
                    .px(px(12.))
                    .py(px(12.))
                    .text_size(px(12.))
                    .text_color(p.ink_muted)
                    .child("No models yet. Add a provider key in model settings."),
            );
        }
        for (group_label, group_brand, list) in groups {
            let mut card = div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .w_full()
                .p(px(4.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.line_soft)
                .bg(p.paper)
                .overflow_hidden();
            for m in &list {
                let id = m.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let name = m.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
                let subtitle = m.get("subtitle").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let cred = m.get("credential").and_then(Value::as_str).unwrap_or("");
                let brand = widgets::model_brand(&id, cred);
                let configured = m.get("configured").and_then(Value::as_bool).unwrap_or(true);
                let selected = id == self.model;
                let is_hosted = hosted_ids.contains(&id.as_str());
                // Only show a second line when it adds information (hosted
                // descriptions); provider names live in the group heading.
                let detail: Option<(String, bool)> = if !subtitle.is_empty() && (is_hosted || subtitle != group_label) {
                    Some((subtitle, is_hosted))
                } else if !configured && !selected {
                    Some(("Needs a key".to_string(), false))
                } else {
                    None
                };
                let choose = id.clone();
                let feel = RowFeel::new(format!("connect.model.row.{id}"), window, cx);
                let fx = feel.sample(window, cx);
                let base: Hsla = if selected { with_alpha(p.ink, 0.06) } else { with_alpha(p.ink, 0.0) };
                let hover: Hsla = if selected { with_alpha(p.ink, 0.08) } else { p.overlay_hover.into() };
                let bg = row_bg(base, hover, fx);
                let mut row = div()
                    .id(SharedString::from(format!("connect_model_opt_{}", sanitize_id(&id))))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .w_full()
                    .rounded(px(8.))
                    .px(px(9.))
                    .py(px(6.))
                    .bg(bg)
                    .opacity((if !configured && !selected { 0.55 } else { 1.0 }) * fx.press_opacity())
                    .on_hover(feel.on_hover())
                    .on_mouse_down(MouseButton::Left, feel.on_down())
                    .on_mouse_up(MouseButton::Left, feel.on_up())
                    .on_mouse_up_out(MouseButton::Left, feel.on_up());
                if configured {
                    row = row.cursor_pointer().on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.set_default_model(&choose, cx);
                        this.model_connect_open = false;
                        cx.notify();
                    }));
                }
                if let Some(b) = brand {
                    row = row.child(widgets::provider_icon(b, &p, 15.));
                } else if let Some(b) = group_brand {
                    row = row.child(widgets::provider_icon(b, &p, 15.));
                }
                let mut text_col = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(16.))
                            .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                            .text_color(p.ink)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name),
                    );
                if let Some((detail, wrap)) = detail {
                    text_col = text_col.child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(14.))
                            .text_color(p.ink_faint)
                            .when(wrap, |d| d.whitespace_normal())
                            .when(!wrap, |d| d.whitespace_nowrap().text_ellipsis())
                            .child(detail),
                    );
                }
                row = row.child(text_col);
                if selected {
                    row = row.child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(18.))
                            .rounded_full()
                            .bg(with_alpha(p.ink, 0.08))
                            .child(widgets::icon(IconName::Check, p.ink, 11.)),
                    );
                }
                card = card.child(row);
            }
            let mut heading = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(4.));
            if let Some(b) = group_brand {
                heading = heading.child(widgets::provider_icon(b, &p, 13.));
            }
            heading = heading.child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink_muted)
                    .child(group_label),
            );
            models_col = models_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .w_full()
                    .child(heading)
                    .child(card),
            );
        }
        body = body.child(models_col);

        // Options: thinking + web search in one tidy card.
        let effort_is_ultra = self.prefs.effort == "max";
        let effort_ultra_tint = ultra_purple(&p);
        let (_, effort_desc) = effort_meta(&self.prefs.effort);
        let web_on = self.prefs.web_search;
        let wfeel = RowFeel::new("connect.web_search", window, cx);
        let wfx = wfeel.sample(window, cx);
        let wbg = row_bg(with_alpha(p.ink, 0.0), p.overlay_hover.into(), wfx);
        let web_row = div()
            .id("connect_web_search")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(9.))
            .w_full()
            .px(px(12.))
            .py(px(9.))
            .bg(wbg)
            .opacity(wfx.press_opacity())
            .cursor_pointer()
            .on_hover(wfeel.on_hover())
            .on_mouse_down(MouseButton::Left, wfeel.on_down())
            .on_mouse_up(MouseButton::Left, wfeel.on_up())
            .on_mouse_up_out(MouseButton::Left, wfeel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.toggle_web_search(cx)))
            .child(widgets::icon(IconName::Globe, if web_on { p.ink } else { p.ink_muted }, 15.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child("Web search"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(p.ink_muted)
                            .child("Look things up online when a question needs fresh info."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(px(32.))
                    .h(px(18.))
                    .p(px(2.))
                    .rounded_full()
                    .bg(if web_on { p.ink } else { p.line_strong })
                    .when(web_on, |d| d.justify_end())
                    .when(!web_on, |d| d.justify_start())
                    .child(div().size(px(14.)).rounded_full().bg(p.paper)),
            );
        let thinking_block = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w_full()
            .px(px(12.))
            .pt(px(10.))
            .pb(px(6.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(7.))
                            .child(widgets::icon(
                                IconName::Brain,
                                if effort_is_ultra { effort_ultra_tint } else { p.ink_muted },
                                14.,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .child("Thinking"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if effort_is_ultra { effort_ultra_tint } else { p.ink_muted })
                            .child(animated_effort_label(
                                "modal",
                                if effort_is_ultra { "Ultra" } else { effort_label(&self.prefs.effort) },
                                if effort_is_ultra { effort_ultra_tint } else { p.ink_muted },
                            )),
                    ),
            )
            .child(self.effort_slider_control(&p, 518.0, window, cx, effort_is_ultra))
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(if effort_is_ultra {
                        effort_ultra_tint
                    } else {
                        p.ink_faint
                    })
                    .whitespace_normal()
                    .child(effort_desc),
            );
        let options_card = div()
            .flex()
            .flex_col()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line_soft)
            .bg(p.paper)
            .overflow_hidden()
            .child(thinking_block)
            .child(div().flex_none().h(px(1.)).bg(p.line_soft).mx(px(12.)))
            .child(web_row);
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .w_full()
                .child(section_label("Options"))
                .child(options_card),
        );

        let settings_btn = widgets::button(
            "connect_open_settings",
            "Model settings",
            widgets::BtnKind::Secondary,
            &p,
            false,
            cx,
            |this, window, cx| {
                this.model_connect_open = false;
                this.settings_tab = SettingsTab::Models;
                this.open_view(View::Settings, window, cx);
            },
        );
        let done_btn = widgets::button(
            "connect_done",
            "Done",
            widgets::BtnKind::Primary,
            &p,
            false,
            cx,
            |this, _w, cx| this.close_model_connect(cx),
        );
        let panel = div()
            .w(px(580.))
            .max_w(relative(0.94))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow(vec![
                BoxShadow::new(px(0.), px(1.), shadow_alpha(&p, 0.10)).blur_radius(px(2.)),
                BoxShadow::new(px(0.), px(16.), shadow_alpha(&p, 0.30))
                    .blur_radius(px(44.))
                    .spread_radius(px(-8.)),
            ])
            .overflow_hidden()
            .occlude()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .px(px(20.))
                    .pt(px(16.))
                    .pb(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(32.))
                            .rounded(px(9.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.paper_sunken)
                            .child(widgets::icon(IconName::Cpu, p.ink_muted, 16.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("Connect your model"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.ink_muted)
                                    .child("Use a plan you're signed in to, or pick the model zWork should use."),
                            ),
                    )
                    .child(close_x),
            )
            .child(div().flex_none().h(px(1.)).bg(p.line_soft))
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .w_full()
                    .px(px(20.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(p.line_soft)
                    .child(settings_btn)
                    .child(done_btn),
            );

        div()
            .id("model_connect_overlay")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .occlude()
            .child(backdrop)
            .child(
                div()
                    .absolute()
                    .top(px(seam + 16.))
                    .left(px(pane_left))
                    .right(px(seam))
                    .bottom(px(seam + 16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(panel),
            )
            .into_any_element()
    }

    /// Simple thinking slider: pill track with blue fill, stop dots and a white
    /// thumb, stepped directly across the 5 effort levels. In `ultra` mode (max
    /// effort) only the fill colour changes — a blue→violet gradient; the
    /// layout, stop dots and thumb stay identical.
    fn effort_slider_control(
        &self,
        p: &Palette,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Root>,
        ultra: bool,
    ) -> AnyElement {
        const PAD: f32 = 16.0;
        const TRACK_H: f32 = 30.0;
        const THUMB: f32 = 28.0;
        const DOT: f32 = 4.5;
        const HIT_H: f32 = 48.0;
        let raw_target = self.effort_slider.read(cx).value().end().clamp(0.0, 4.0);
        // Short eased tween for the visual fill/thumb; the slider state and
        // effort logic stay stepped.
        let raw = window.with_id(ElementId::Name("effort.slider.tween".into()), |window| {
            gpui_kit::base::transition(
                "value",
                raw_target,
                gpui_kit::base::Transition::new(Duration::from_millis(140)).ease(ease_smooth()),
                window,
                cx,
            )
        });
        let raw = raw.clamp(0.0, 4.0);
        let pct = raw / 4.0;
        let inner_w = (width - 2.0 * PAD).max(40.0);
        let center_x = PAD + pct * inner_w;
        let fill_frac = (center_x / width).clamp(0.0, 1.0);
        let blue = rgba(0x6f8df8ff);

        // Visual track: rounded pill, fill from the left edge, 5 stop dots.
        let mut track_visual = div()
            .absolute()
            .top(px((HIT_H - TRACK_H) / 2.0))
            .left(px(0.))
            .right(px(0.))
            .h(px(TRACK_H))
            .rounded_full()
            .bg(with_alpha(p.ink, 0.14))
            .overflow_hidden();
        let mut fill = div()
            .absolute()
            .top(px(0.))
            .bottom(px(0.))
            .left(px(0.))
            .right(relative(1.0 - fill_frac))
            .rounded_l(px(TRACK_H / 2.0));
        fill = if ultra {
            // Start of the gradient takes the active model/company's brand
            // colour and blends into the Ultra violet at the far end.
            let brand_start = widgets::brand_color(self.composer_model_brand(), p);
            fill.bg(linear_gradient(
                90.0,
                linear_color_stop(brand_start, 0.0),
                linear_color_stop(rgba(0xb096fbff), 1.0),
            ))
        } else {
            fill.bg(blue)
        };
        track_visual = track_visual.child(fill);
        for i in 0..EFFORTS.len() {
            let x = PAD + (i as f32 / (EFFORTS.len() - 1) as f32) * inner_w;
            let passed = i as f32 <= raw + 0.01;
            track_visual = track_visual.child(
                div()
                    .absolute()
                    .top(px((TRACK_H - DOT) / 2.0))
                    .left(px(x - DOT / 2.0))
                    .size(px(DOT))
                    .rounded_full()
                    .bg(if passed {
                        with_alpha(rgba(0xffffffff), 0.45)
                    } else {
                        with_alpha(p.ink, 0.35)
                    }),
            );
        }

        // Invisible interactive slider layer: maps pointer across the inner
        // [PAD, width-PAD] span so the thumb lines up with the stop dots.
        let indicator = SliderIndicator::new(&self.effort_slider)
            .relative()
            .w_full()
            .h(px(TRACK_H))
            .child(
                SliderThumb::new(&self.effort_slider)
                    .axis(Axis::Horizontal)
                    .absolute()
                    .top(px((TRACK_H - THUMB) / 2.0))
                    .left(relative(pct))
                    .ml(px(-THUMB / 2.0))
                    .size(px(THUMB))
                    .rounded_full()
                    .bg(rgba(0xf7f7f8ff))
                    .cursor_grabbing()
                    .shadow(vec![BoxShadow::new(px(0.), px(1.), with_alpha(p.shadow, 0.28))
                        .blur_radius(px(3.))]),
            );
        let hit = SliderTrack::new(&self.effort_slider)
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h(px(HIT_H))
            .px(px(PAD))
            .flex()
            .items_center()
            .cursor_grab()
            .child(indicator);

        div()
            .relative()
            .w(px(width))
            .h(px(HIT_H))
            .cursor_grab()
            .child(track_visual)
            .child(hit)
            .into_any_element()
    }

    fn render_effort_menu(&self, below: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let _ = window;
        let ultra = self.prefs.effort == "max";
        let model_name = self.composer_model_display_name();
        let effort = if ultra { "Ultra" } else { effort_label(&self.prefs.effort) };
        let effort_color = if ultra { ultra_purple(&p) } else { p.ink_muted };
        // Same card as always — only the effort label and slider colours change
        // when the model is at its maximum ("Ultra") level.
        let panel = div()
            .flex()
            .flex_col()
            .w(px(300.))
            .p(px(14.))
            .rounded(px(18.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow(shadow_pop(&p))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .w_full()
                    .pb(px(10.))
                    .when_some(self.composer_model_brand(), |d, b| {
                        d.child(widgets::provider_icon(b, &p, 14.))
                    })
                    .child(
                        div()
                            .min_w(px(0.))
                            .max_w(px(170.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(model_name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(effort_color)
                            .child(animated_effort_label("popover", effort, effort_color)),
                    )
                    .child(widgets::icon(IconName::ChevronRight, p.ink_faint, 14.)),
            )
            .child(self.effort_slider_control(&p, 272.0, window, cx, ultra))
            // What the level means, in words: "Medium" alone says little.
            .child(
                div()
                    .pt(px(10.))
                    .w_full()
                    // Room for two lines, so the menu doesn't change height while you drag.
                    .min_h(px(44.))
                    .text_center()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(p.ink_muted)
                    .child(effort_meta(&self.prefs.effort).1),
            );
        let wrap = div()
            .absolute()
            .right(px(0.))
            .w(px(300.))
            .occlude()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down);
        let wrap = if below {
            wrap.top(relative(1.0)).pt(px(8.))
        } else {
            wrap.bottom(relative(1.0)).pb(px(8.))
        };
        let dy = if below { -4.0 } else { 4.0 };
        wrap.child(panel.with_animation(
            "effort_menu_in",
            Animation::new(Duration::from_millis(260)).with_easing(ease_snap()),
            move |d: Div, t| d.opacity(t).relative().top(px(dy * (1.0 - t))),
        ))
        .into_any_element()
    }

    fn render_model_picker(&self, below: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let all = self.models();
        let hosted_ids = ["zwork-auto", "zwork-free", "zwork-apex"];
        let own: Vec<Value> = all
            .iter()
            .filter(|m| {
                let id = m.get("id").and_then(Value::as_str).unwrap_or("");
                !hosted_ids.contains(&id)
            })
            .cloned()
            .collect();
        let real_selected = own
            .iter()
            .any(|m| m.get("id").and_then(Value::as_str) == Some(self.model.as_str()));
        let selected_id: String = if real_selected { self.model.clone() } else { "zwork-auto".into() };
        let plan_rank: u8 = self
            .user
            .as_ref()
            .and_then(|u| u.get("tier").and_then(Value::as_str))
            .map(|t| match t {
                "max" => 2,
                "pro" => 1,
                _ => 0,
            })
            .unwrap_or(0);

        struct PickRow {
            key: String,
            name: String,
            chip: Option<String>,
            subtitle: String,
            selected: bool,
            locked: bool,
            configured: bool,
            wrap_subtitle: bool,
            brand: Option<&'static str>,
            /// Some((model id, locked)) for clickable rows. Locked rows close the menu
            /// and point at the Pro plan, mirroring upstream's setView("plan").
            click: Option<(String, bool)>,
        }

        let mut rows: Vec<PickRow> = Vec::new();
        // Upstream frontend-synthesized hosted lineup, always listed first.
        let hosted: [(&str, &str, &str, &str, u8); 3] = [
            (
                "zwork-auto",
                "zWork",
                "",
                "Picks the right model for each task · sign in to zWork to use",
                0,
            ),
            (
                "zwork-free",
                "zWork free",
                "",
                "Doesn't use your allowance · may train on your data · sign in to zWork to use",
                0,
            ),
            ("zwork-apex", "Apex", "30×", "Smartest · sign in to zWork to use", 1),
        ];
        for (id, name, chip, subtitle, plan) in hosted {
            let backend = all.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(id));
            let configured = backend
                .and_then(|m| m.get("configured").and_then(Value::as_bool))
                .unwrap_or(false);
            let locked = plan_rank < plan;
            let click = if configured || locked {
                Some((id.to_string(), locked))
            } else if self.prefs.cloud_token.is_empty() {
                // "sign in to zWork to use": the row takes them there.
                Some((SIGN_IN_ROW.to_string(), false))
            } else {
                None
            };
            // "sign in" only while signed out (the same test the click uses); these fixed
            // lines said it even after you'd signed in.
            const SIGN_IN: &str = " · sign in to zWork to use";
            let mut subtitle = backend
                .and_then(|m| m.get("subtitle").and_then(Value::as_str))
                .unwrap_or(subtitle)
                .replace(SIGN_IN, "");
            if self.prefs.cloud_token.is_empty() {
                subtitle.push_str(SIGN_IN);
            }
            if locked {
                subtitle.push_str(" · Pro plan");
            }
            rows.push(PickRow {
                key: id.to_string(),
                name: name.to_string(),
                chip: (!chip.is_empty()).then(|| chip.to_string()),
                subtitle,
                selected: selected_id == id,
                locked,
                configured,
                wrap_subtitle: true,
                brand: None,
                click,
            });
        }
        // Configured / custom models from /api/providers follow the hosted rows.
        for m in &own {
            let id_s = m.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = m.get("name").and_then(Value::as_str).unwrap_or(&id_s).to_string();
            let credential = m.get("credential").and_then(Value::as_str).unwrap_or("");
            let brand = widgets::model_brand(&id_s, credential);
            let mut subtitle = m.get("subtitle").and_then(Value::as_str).unwrap_or("").to_string();
            // "Ollama (local) · http://127.0.0.1:11434/v1": the address means nothing here (Settings keeps it).
            if let Some(at) = subtitle.find(" · http") {
                subtitle.truncate(at);
            }
            let configured = m.get("configured").and_then(Value::as_bool).unwrap_or(true);
            if !configured && !subtitle.to_lowercase().contains("sign in") {
                if !subtitle.is_empty() {
                    subtitle.push_str(" · ");
                }
                subtitle.push_str("needs a key");
            }
            let click = configured.then(|| (id_s.clone(), false));
            rows.push(PickRow {
                key: id_s.clone(),
                name,
                chip: None,
                subtitle,
                selected: selected_id == id_s,
                locked: false,
                configured,
                wrap_subtitle: false,
                brand,
                click,
            });
        }

        // Fit the whole popover inside the window above the composer so the top
        // rows are never clipped; the model list takes the remaining space.
        let vh = f32::from(window.viewport_size().height);
        let panel_max_h = (vh - 170.0).clamp(180.0, 360.0);
        let list_max_h = (panel_max_h - 54.0).max(96.0);

        // One highlight slides between the rows (React's GlideGroup). It lives inside the
        // scroll container so it scrolls with them; subtitles wrap, so rows are measured.
        let glide = crate::ui::motion::Glide::new("composer.model.glide", window, cx);
        let active = rows.iter().position(|r| r.selected);
        let hl = glide.highlight(|i| glide.measured(i).0, active, |i| glide.measured(i).1, &p, window, cx).rounded(px(8.));
        let mut list = div()
            .id("model_picker_scroll")
            .relative()
            .on_hover(glide.leave())
            .child(glide.probe_root())
            .child(hl)
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(list_max_h))
            .overflow_y_scroll()
            .flex_none();
        let any_brand = rows.iter().any(|r| r.brand.is_some());
        for (i, spec) in rows.into_iter().enumerate() {
            let feel = RowFeel::new(format!("model.row.{}", spec.key), window, cx);
            let fx = feel.sample(window, cx);
            // The sliding highlight shows the hover; the chosen row keeps its own tint.
            let bg: Hsla = if spec.selected { with_alpha(p.ink, 0.05) } else { with_alpha(p.ink, 0.0) };
            // The alert or lock icon marks a row that can't be used; dimming it too made it unreadable.
            let row_opacity = fx.press_opacity();
            let mut row = div()
                .id(SharedString::from(format!("pick_model_{}", spec.key)))
                .relative()
                .child(glide.probe(i))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .w_full()
                .rounded(px(8.))
                .px(px(10.))
                .py(px(8.))
                .bg(bg)
                .opacity(row_opacity)
                .on_hover(feel.on_hover_with(glide.enter(i)))
                .on_mouse_down(MouseButton::Left, feel.on_down())
                .on_mouse_up(MouseButton::Left, feel.on_up())
                .on_mouse_up_out(MouseButton::Left, feel.on_up());
            if let Some((choose, locked)) = spec.click.clone() {
                row = row.cursor_pointer().on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    if locked {
                        this.show_model_picker = false;
                        this.toast("Apex is included with the Pro plan.");
                        cx.notify();
                    } else if choose == SIGN_IN_ROW {
                        // Only the sign-in page: local chats and settings stay as they are,
                        // and its "Continue without an account" comes back here.
                        this.show_model_picker = false;
                        this.auth_error = None;
                        this.screen = Screen::Login;
                        cx.notify();
                    } else {
                        this.set_default_model(&choose, cx);
                    }
                }));
            }
            let content = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .min_w(px(0.))
                        .when_some(spec.brand, |d, b| d.child(widgets::provider_icon(b, &p, 14.)))
                        // Rows without a brand keep its place, so every name starts in one line.
                        .when(spec.brand.is_none() && any_brand, |d| d.child(div().flex_none().size(px(14.))))
                        .child(
                            div()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child(spec.name.clone()),
                        )
                        .when_some(spec.chip.clone(), |d, chip| {
                            let tip = format!("Uses about {chip} more of your allowance than zWork");
                            d.child(
                                div()
                                    .id(SharedString::from(format!("pick_chip_{}", spec.key)))
                                    .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(p.paper_sunken)
                                    .px(px(6.))
                                    .py(px(1.))
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink_soft)
                                    .child(chip),
                            )
                        }),
                )
                .child({
                    let sub = div()
                        .text_size(px(11.))
                        .text_color(p.ink_soft)
                        // Line up under the name when a brand icon sits before it.
                        .when(any_brand, |d| d.pl(px(20.)))
                        .child(spec.subtitle.clone());
                    if spec.wrap_subtitle {
                        sub.line_height(px(16.)).whitespace_normal()
                    } else {
                        sub.whitespace_nowrap().overflow_hidden().text_ellipsis()
                    }
                });
            row = row.child(content);
            if spec.locked {
                row = row.child(widgets::icon(IconName::Lock, p.ink_faint, 14.));
            } else if !spec.configured {
                row = row.child(widgets::icon(IconName::CircleAlert, p.ink_faint, 14.));
            } else if spec.selected {
                row = row.child(widgets::icon(IconName::Check, p.ink, 14.));
            }
            list = list.child(row);
        }

        // One entry point for everything about connecting/choosing a model
        // lives in its own window, keeping this menu short enough to fit.
        let connect_feel = RowFeel::new("model.connect", window, cx);
        let connect_fx = connect_feel.sample(window, cx);
        let connect_bg = row_bg(with_alpha(p.ink, 0.0), p.overlay_hover.into(), connect_fx);
        let connect_row = div()
            .id("picker_connect_model")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .w_full()
            .rounded(px(8.))
            .px(px(10.))
            .py(px(8.))
            .bg(connect_bg)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(mix_hsla(p.ink_soft.into(), p.ink.into(), connect_fx.hover))
            .opacity(connect_fx.press_opacity())
            .cursor_pointer()
            .on_hover(connect_feel.on_hover())
            .on_mouse_down(MouseButton::Left, connect_feel.on_down())
            .on_mouse_up(MouseButton::Left, connect_feel.on_up())
            .on_mouse_up_out(MouseButton::Left, connect_feel.on_up())
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.open_model_connect(cx)))
            .child(widgets::icon(IconName::Plus, p.ink_muted, 14.))
            .child("Connect a model…");

        let panel = div()
            .flex()
            .flex_col()
            .w(px(320.))
            .max_h(px(panel_max_h))
            .p(px(4.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_raised)
            .shadow(shadow_pop(&p))
            .overflow_hidden()
            .child(list)
            .child(div().flex_none().h(px(1.)).bg(p.line).my(px(4.)))
            .child(connect_row);

        // Anchored to the model trigger's right edge; menu-in 260ms cubic-bezier(.32,.72,0,1).
        let wrap = div()
            .absolute()
            .right(px(0.))
            .w(px(320.))
            .occlude()
            .on_mouse_down(MouseButton::Left, swallow_mouse_down);
        let wrap = if below { wrap.top(relative(1.0)).pt(px(8.)) } else { wrap.bottom(relative(1.0)).pb(px(8.)) };
        let dy = if below { -4.0 } else { 4.0 };
        wrap.child(panel.with_animation(
            "model_picker_in",
            Animation::new(Duration::from_millis(260)).with_easing(ease_snap()),
            move |d: Div, t| d.opacity(t).relative().top(px(dy * (1.0 - t))),
        ))
        .into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Free helpers
// ---------------------------------------------------------------------------

/// Streaming plain-text renderer with a 2px blinking caret (1s step-end) at the end
/// of the last line. Keeps fast token streams smooth by skipping markdown parsing
/// until the reply settles, like upstream's TypewriterText → AssistantMarkdown swap.
pub(crate) fn render_streaming_text(text: &str, p: &Palette, prefix: &str) -> AnyElement {
    let trimmed = text.trim();
    let mut lines: Vec<&str> = trimmed.split('\n').collect();
    if lines.is_empty() {
        lines.push("");
    }
    let last_idx = lines.len() - 1;
    let line = body_px() * 26.0 / 15.0;
    let mut col = div()
        .flex()
        .flex_col()
        .w_full()
        .font_family(crate::ui::markdown_view::reply_font())
        .text_size(px(body_px()))
        .line_height(px(line))
        .text_color(p.ink);
    for (i, text) in lines.iter().enumerate() {
        if i == last_idx {
            let ink = p.ink;
            let row = div().w_full().min_h(px(line)).pr(px(6.)).whitespace_normal().child(
                SelectableRichText::new(ElementId::Name(format!("chat_sel_stream_{prefix}_{i}").into()), text.to_string()).with_animation(
                    SharedString::from(format!("{prefix}_caret_blink")),
                    Animation::new(Duration::from_secs(1)).repeat().with_steps(2),
                    move |el: SelectableRichText, t| if t < 0.25 { el.caret(ink.into()) } else { el },
                ),
            );
            col = col.child(row);
        } else {
            col = col.child(
                div()
                    .w_full()
                    .min_h(px(line))
                    .whitespace_normal()
                    .child(SelectableRichText::new(
                        ElementId::Name(format!("chat_sel_stream_{prefix}_{i}").into()),
                        text.to_string(),
                    )),
            );
        }
    }
    col.into_any_element()
}

/// Tool accordion "INPUT" / "OUTPUT" block: uppercase 11px medium faint label + a
/// rounded-md border-line bg-paper-sunken px-2.5 py-1.5 12px/20px mono pre.
/// `scroll_key` = Some → input (scrolls horizontally, nowrap); None → output (wraps, max-h 72).
fn tool_pre_block(label: &str, text: String, p: &Palette, key: SharedString, scroll_x: bool) -> AnyElement {
    let mut pre = div()
        .id(key)
        .w_full()
        .rounded(px(6.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_sunken)
        .px(px(10.))
        .py(px(6.))
        .font_family("Consolas")
        .text_size(px(12.))
        .line_height(px(20.))
        .text_color(p.ink_muted);
    pre = if scroll_x {
        pre.overflow_x_scroll().child(div().whitespace_nowrap().child(text))
    } else {
        pre.max_h(px(288.)).overflow_y_scroll().child(div().whitespace_normal().child(text))
    };
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(
            div()
                .mb(px(2.))
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink_faint)
                .child(label.to_string()),
        )
        .child(pre)
        .into_any_element()
}

/// Last user message text in a chat (used by Retry / Regenerate re-send).
fn last_user_text(chat: &UiChat) -> Option<String> {
    chat.messages
        .iter()
        .rev()
        .find(|m| m.role == Role::User)
        .map(|m| m.text.clone())
        .filter(|t| !t.trim().is_empty())
}

/// Sum of `cost_usd` across a chat's message usage records (0 when no usage data).
fn chat_usage_cost(chat: &UiChat) -> f64 {
    chat.messages
        .iter()
        .filter_map(|m| m.usage.as_ref())
        .filter_map(|u| {
            u.get("cost_usd")
                .or_else(|| u.get("costUsd"))
                .and_then(Value::as_f64)
        })
        .filter(|c| c.is_finite() && *c > 0.0)
        .sum()
}

/// Export as JSON: pretty-printed array of the chat's messages (role / content / extras).
fn chat_to_json(chat: &UiChat) -> String {
    let msgs: Vec<Value> = chat
        .messages
        .iter()
        .map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
            };
            let mut obj = serde_json::Map::new();
            obj.insert("role".into(), serde_json::json!(role));
            obj.insert("content".into(), serde_json::json!(m.text));
            if m.created_at != 0 {
                obj.insert("created_at".into(), serde_json::json!(m.created_at));
            }
            if !m.thinking.trim().is_empty() {
                obj.insert("thinking".into(), serde_json::json!(m.thinking));
            }
            if !m.tools.is_empty() {
                let tools: Vec<Value> = m
                    .tools
                    .iter()
                    .map(|t| serde_json::json!({"name": t.name, "label": t.label, "done": t.done, "ok": t.ok}))
                    .collect();
                obj.insert("tools".into(), Value::Array(tools));
            }
            if let Some(err) = &m.error {
                obj.insert("error".into(), serde_json::json!(err));
            }
            Value::Object(obj)
        })
        .collect();
    serde_json::to_string_pretty(&Value::Array(msgs)).unwrap_or_else(|_| "[]".into())
}

fn chat_to_markdown(chat: &UiChat) -> String {
    let mut out = format!("# {}\n\n", chat.display_title());
    for m in &chat.messages {
        match m.role {
            Role::User => {
                out.push_str("**You**\n\n");
                out.push_str(&m.text);
                out.push_str("\n\n");
            }
            Role::Assistant => {
                if !m.thinking.is_empty() {
                    out.push_str(&format!("> Thinking: {}\n\n", m.thinking.replace('\n', "\n> ")));
                }
                for t in &m.tools {
                    out.push_str(&format!("- Tool `{}`{}\n", t.label, if t.done { " (done)" } else { "" }));
                }
                if !m.tools.is_empty() {
                    out.push('\n');
                }
                if !m.text.trim().is_empty() {
                    out.push_str(m.text.trim());
                    out.push_str("\n\n");
                }
                if let Some(err) = &m.error {
                    out.push_str(&format!("> Error: {err}\n\n"));
                }
            }
            Role::System => {}
        }
    }
    out
}

fn sanitize_id(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

fn format_usage_fields(u: &Value) -> String {
    let num = |keys: &[&str]| -> Option<u64> {
        keys.iter().find_map(|k| {
            u.get(*k).and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_i64().map(|n| n.max(0) as u64))
            })
        })
    };
    let input = num(&["prompt_tokens", "input_tokens", "input"]);
    let output = num(&["completion_tokens", "output_tokens", "output"]);
    let total = num(&["total_tokens", "total"]);
    let cost = u
        .get("cost_usd")
        .or_else(|| u.get("costUsd"))
        .and_then(Value::as_f64)
        .filter(|c| c.is_finite() && *c > 0.0);
    // Upstream UsageCaption: "↑in ↓out · $cost" (mono); without in/out fields fall back to "· N tokens".
    match (input, output) {
        (Some(i), Some(o)) if i > 0 || o > 0 => {
            let mut s = format!("↑{} ↓{}", format_tokens(i), format_tokens(o));
            if let Some(c) = cost {
                s.push_str(&format!(" · ${c:.4}"));
            }
            s
        }
        _ => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(t) = total {
                if t > 0 {
                    parts.push(format!("{} tokens", format_tokens(t)));
                }
            }
            if let Some(c) = cost {
                parts.push(format!("${c:.4}"));
            }
            if parts.is_empty() {
                String::new()
            } else {
                format!("· {}", parts.join(" · "))
            }
        }
    }
}

/// A menu that opens downward is painted after the page under it (the chat list), so the
/// list can't cover it or take its clicks, and the page's scroll area doesn't clip it.
fn lift_menu(menu: AnyElement) -> AnyElement {
    deferred(menu).with_priority(1).into_any_element()
}
