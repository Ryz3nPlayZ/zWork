//! Small shared UI primitives styled with the Parchment palette.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Root;
use crate::theme::Palette;
use crate::ui::motion;

pub fn icon(name: IconName, color: Rgba, size: f32) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .text_color(color)
        .text_size(px(size))
        .child(name)
        .into_any_element()
}

/// Which brand mark a model should show (Claude / OpenAI / DeepSeek / ...), if any.
pub fn model_brand(id: &str, credential: &str) -> Option<&'static str> {
    let id = id.to_lowercase();
    let cred = credential.to_lowercase();
    if id == "direct:claude"
        || cred == "direct_claude"
        || cred == "anthropic"
        || cred == "claude_code"
        || id == "__claude_code__"
        || id.contains("claude")
        || id.contains("sonnet")
        || id.contains("opus")
        || id.contains("haiku")
    {
        Some("claude")
    } else if id == "direct:codex"
        || cred == "direct_codex"
        || cred == "openai"
        || cred == "chatgpt_plan"
        || id.starts_with("chatgpt:")
        || id.starts_with("gpt-")
        || id.contains("/gpt-")
        || id.contains("codex")
    {
        Some("openai")
    } else if id.contains("deepseek") {
        Some("deepseek")
    } else if id.contains("qwen") || id.contains("qwq") || id.contains("qvq") || id.contains("tongyi") {
        Some("qwen")
    } else if id.contains("kimi") || id.contains("moonshot") {
        Some("kimi")
    } else if id.contains("glm")
        || id.contains("z-ai")
        || id.contains("zhipu")
        || id.contains("chatglm")
        || id.contains("codegeex")
        || id.starts_with("zai")
    {
        Some("zai")
    } else if id.contains("minimax") {
        Some("minimax")
    } else if id.contains("mimo") || id.contains("xiaomi") {
        Some("xiaomi")
    } else if id.contains("grok") || id.contains("xai") {
        Some("grok")
    } else if id.contains("gemini") || id.contains("gemma") || id.contains("veo-") || id.contains("google/") {
        Some("gemini")
    } else if id.contains("llama") || id.contains("meta-") || id.starts_with("meta/") || id.contains("/meta/") {
        Some("meta")
    } else if id.contains("mistral")
        || id.contains("codestral")
        || id.contains("devstral")
        || id.contains("pixtral")
        || id.contains("magistral")
        || id.contains("mixtral")
    {
        Some("mistral")
    } else if id.contains("perplexity") || id.contains("sonar") {
        Some("perplexity")
    } else if id.contains("nvidia") || id.contains("nemotron") {
        Some("nvidia")
    } else if id.contains("doubao") || id.contains("bytedance") || id.starts_with("seed-") {
        Some("bytedance")
    } else if id.contains("ernie") || id.contains("wenxin") || id.contains("baidu") {
        Some("baidu")
    } else if id.contains("ollama") {
        Some("ollama")
    } else if cred == "opencode-go" || cred == "opencode" || id.starts_with("opencode") {
        Some("opencode")
    } else {
        None
    }
}

/// Vivid brand colour for the active model family (used for accent gradients
/// like the "Ultra" effort slider). Falls back to zWork blue when unknown.
pub fn brand_color(brand: Option<&str>, p: &Palette) -> Rgba {
    match brand {
        Some("claude") => rgba(0xd97757ff),
        Some("openai") => rgba(0x10a37fff),
        Some("opencode") => rgba(0x3b82f6ff),
        Some("deepseek") => rgba(0x4d6bfeff),
        Some("qwen") => rgba(0x615cedff),
        Some("kimi") => rgba(0x1f6fffff),
        Some("zai") => rgba(0x3859ffff),
        Some("minimax") => rgba(0xe63946ff),
        Some("xiaomi") => rgba(0xff6900ff),
        Some("grok") => {
            if p.is_dark {
                rgba(0xb8bcc9ff)
            } else {
                rgba(0x3f3f46ff)
            }
        }
        Some("gemini") | Some("google") => rgba(0x4e8cffff),
        Some("meta") => rgba(0x0866ffff),
        Some("mistral") => rgba(0xfa520fff),
        Some("ollama") => rgba(0x8b8b94ff),
        Some("bytedance") => rgba(0x1664ffff),
        Some("baidu") => rgba(0x2932e1ff),
        Some("perplexity") => rgba(0x20808dff),
        Some("nvidia") => rgba(0x76b900ff),
        _ => rgba(0x6f8df8ff),
    }
}

/// Circular avatar: the user's custom profile picture when one is set
/// (cropped to a circle), otherwise an initials badge.
pub fn avatar(path: Option<&std::path::Path>, initials: &str, size: f32, p: &Palette) -> AnyElement {
    if let Some(path) = path.filter(|path| path.exists()) {
        return div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(size))
            .rounded_full()
            .overflow_hidden()
            .border_1()
            .border_color(p.line)
            .child(
                img(std::path::PathBuf::from(path))
                    .size(px(size))
                    .rounded_full()
                    .object_fit(ObjectFit::Cover),
            )
            .into_any_element();
    }
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(p.overlay_selected)
        .border_1()
        .border_color(p.line)
        .text_size(px((size * 0.4).max(9.)))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(initials.to_string())
        .into_any_element()
}

/// A crew member: their initials on a tint of their colour, like `CrewAvatar` in React.
pub fn member_avatar(color: Option<Rgba>, initials: &str, size: f32, p: &Palette) -> AnyElement {
    // Not `motion::mix_rgb`: that blends through other hues, and the colour is how you know them.
    use crate::ui::views::lerp_color;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(color.map_or(p.paper_sunken, |c| lerp_color(p.paper_raised, c, 0.24)))
        .border_1()
        .border_color(color.map_or(p.line, |c| lerp_color(p.line, c, 0.30)))
        .text_size(px((size * 0.4).max(9.)))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(initials.to_string())
        .into_any_element()
}

/// Brand-mark icon for a model row / connection card.
pub fn provider_icon(brand: &str, p: &Palette, size: f32) -> AnyElement {
    let (path, color) = match brand {
        "claude" => ("brand/claude.svg", rgba(0xd97757ff)),
        "openai" => ("brand/openai.svg", p.ink),
        "opencode" => ("brand/opencode.svg", p.ink),
        "deepseek" => ("brand/deepseek.svg", rgba(0x4d6bfeff)),
        "qwen" => ("brand/qwen.svg", rgba(0x615cedff)),
        "kimi" => ("brand/kimi.svg", p.ink),
        "zai" => ("brand/zai.svg", rgba(0x3859ffff)),
        "minimax" => ("brand/minimax.svg", rgba(0xe63946ff)),
        "xiaomi" => ("brand/xiaomi.svg", rgba(0xff6900ff)),
        "grok" => ("brand/grok.svg", p.ink),
        "gemini" => ("brand/gemini.svg", rgba(0x4e8cffff)),
        "meta" => ("brand/meta.svg", rgba(0x0866ffff)),
        "mistral" => ("brand/mistral.svg", rgba(0xfa520fff)),
        "ollama" => ("brand/ollama.svg", p.ink),
        "bytedance" => ("brand/bytedance.svg", p.ink),
        "baidu" => ("brand/baidu.svg", rgba(0x2932e1ff)),
        "perplexity" => ("brand/perplexity.svg", rgba(0x20808dff)),
        "nvidia" => ("brand/nvidia.svg", rgba(0x76b900ff)),
        "google" => ("brand/google.svg", rgba(0x4285f4ff)),
        _ => ("brand/zwork.svg", p.ink),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .child(svg().path(path).size(px(size)).text_color(color))
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// House `.press` feedback for widgets that don't have a `Window` handle in
/// their signature: a crisp press dip (true `scale(.97)` is not available on
/// GPUI boxes) layered over the 140ms hover colour.
pub fn press_feedback(el: Stateful<Div>, pressed_bg: Option<Rgba>) -> Stateful<Div> {
    el.active(move |s| {
        let s = s.opacity(1.0 - motion::PRESS_OPACITY_DIP * 1.4);
        match pressed_bg {
            Some(bg) => s.bg(bg),
            None => s,
        }
    })
}

/// Old: new code uses `page::button`.
pub fn button<F>(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: BtnKind,
    p: &Palette,
    disabled: bool,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let label: SharedString = label.into();
    let transparent = rgba(0x00000000);
    // design.md + Page.tsx `Button`: h-8 r8 px-3 gap-1.5 12.5 medium.
    //   primary   bg-ink text-paper hover:bg-ink/90
    //   secondary border-line bg-paper text-ink hover:bg-paper-sunken
    //   danger    border-error/50 bg-error/10 text-ink hover:bg-error/15
    //   ghost     transparent, ink-soft, hover state-hover
    // Disabled is opacity 40% and non-interactive.
    let (bg, fg, border, hover, pressed) = match kind {
        BtnKind::Primary => (
            p.ink,
            p.paper,
            p.ink,
            motion::mix_rgb(p.ink, p.paper, 0.10),
            motion::mix_rgb(p.ink, p.paper, 0.20),
        ),
        BtnKind::Secondary => (p.paper, p.ink, p.line, p.paper_sunken, p.paper_soft),
        BtnKind::Ghost => (transparent, p.ink_soft, transparent, p.overlay_hover, p.overlay_selected),
        BtnKind::Danger => (
            p.error.opacity(0.10),
            p.ink,
            p.error.opacity(0.50),
            p.error.opacity(0.15),
            p.error.opacity(0.22),
        ),
    };
    let mut el = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(12.5))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        // Block mouse events from reaching window-drag surfaces underneath
        // (e.g. the Boot background drag layer), so the button keeps its click.
        .occlude();
    if !disabled {
        el = press_feedback(
            el.cursor_pointer().hover(move |s| s.bg(hover)),
            Some(pressed),
        )
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)));
    } else {
        el = el.opacity(0.4);
    }
    el.child(label).into_any_element()
}

pub fn icon_button<F>(
    id: impl Into<ElementId>,
    name: IconName,
    p: &Palette,
    active: bool,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
{
    let bg = if active { p.overlay_selected } else { rgba(0x00000000) };
    let el = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(30.))
        .rounded(px(8.))
        .bg(bg)
        .cursor_pointer()
        .occlude()
        .hover(move |s| s.bg(p.overlay_hover))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| f(this, window, cx)));
    press_feedback(el, Some(p.overlay_selected))
        .child(icon(name, p.ink_muted, 16.))
        .into_any_element()
}

/// Parchment-style toggle switch. The knob travels and the track tints through
/// a stateful GPUI spring: it adopts the current state on mount (no boot
/// animation) and glides between off/on when clicked.
pub fn toggle<F>(
    id: impl Into<ElementId>,
    on: bool,
    p: &Palette,
    cx: &mut Context<Root>,
    f: F,
) -> AnyElement
where
    F: Fn(&mut Root, bool, &mut Window, &mut Context<Root>) + 'static,
{
    let id: ElementId = id.into();
    let spring_id = motion::key("widget.toggle", id.to_string());
    // Critically-ish damped, quick (~160ms) travel with no perceptible bounce.
    let spring = SpringConfig::new(620.0, 47.0, 1.0);
    // Off is an outline with a muted knob, so it can't be taken for on or for disabled.
    let (off_track, on_track) = (motion::clear(p.ink), p.ink);
    let (off_edge, on_edge) = (p.ink_muted, p.ink);
    let (off_knob, on_knob) = (p.ink_muted, p.paper);
    let ring = crate::ui::page::focus_ring(p);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .w(px(32.))
        .h(px(18.))
        .p(px(1.5))
        .rounded_full()
        .border(px(1.5))
        .cursor_pointer()
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .tab_index(0)
        .focus_visible(move |s| s.shadow(ring))
        .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| {
            cx.stop_propagation();
            f(this, !on, window, cx)
        }))
        .with_spring(
            spring_id,
            SpringAnimation::new(spring).to(if on { 1.0_f32 } else { 0.0 }).with_epsilon(0.002),
            move |this, phase: f32| {
                let t = phase.clamp(0.0, 1.0);
                let travel = phase.clamp(0.0, 1.08) * 14.0;
                this.bg(motion::mix(off_track, on_track, t))
                    .border_color(motion::mix(off_edge, on_edge, t))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .size(px(12.))
                            .ml(px(travel))
                            .rounded_full()
                            .bg(motion::mix(off_knob, on_knob, t)),
                    )
            },
        )
        .into_any_element()
}

/// Old: new code uses `page::text_field`.
pub fn input_box(p: &Palette, state: &Entity<InputState>) -> AnyElement {
    let _ = p;
    // 32px like the buttons beside it (the kit's medium input is 2rem, 28px at this app's rem).
    // `Styled::h`, not `Input::h`, which only sizes multi-line inputs.
    div().w_full().child(Styled::h(Input::new(state).cleanable(true), px(32.))).into_any_element()
}

pub fn textarea_box(p: &Palette, state: &Entity<TextareaState>, bordered: bool) -> AnyElement {
    let _ = p;
    div().w_full().child(Textarea::new(state).bordered(bordered)).into_any_element()
}

/// design.md card: `rounded-2xl border border-line bg-paper-raised p-4 gap-3`.
pub fn card(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .p(px(16.))
        .gap(px(12.))
        .rounded(px(16.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_raised)
}

/// Inline keyboard hint, e.g. the `Ctrl+N` chip in the empty-chats note:
/// `rounded border border-line bg-paper-raised px-1 py-px font-mono
/// text-[10.5px] text-ink-muted`.
pub fn kbd(text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_raised)
        .px(px(4.))
        .py(px(1.))
        .font_family("Consolas")
        .text_size(px(10.5))
        .line_height(px(14.))
        .text_color(p.ink_muted)
        .child(text.into())
        .into_any_element()
}

pub fn card_flat(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .p(px(14.))
        .gap(px(10.))
        .rounded(px(12.))
        .border_1()
        .border_color(p.line_soft)
        .bg(p.paper)
}

pub fn page_title(text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    div()
        .text_size(px(22.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.into())
        .into_any_element()
}

pub fn page_subtitle(text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    div().text_size(px(13.)).text_color(p.ink_muted).child(text.into()).into_any_element()
}

/// Group heading above a card/list: `text-[13.5px] font-semibold text-ink`
/// (SettingsParts.tsx `Group`, design.md section heading). Callers pass the
/// final cased copy.
pub fn section_label(text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    div()
        .text_size(px(13.5))
        .line_height(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.into())
        .into_any_element()
}
