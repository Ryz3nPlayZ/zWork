//! Artifact cards in assistant messages + the artifact side panel
//! (Claude/ChatGPT-style): rendered document / table / chart / diagram / live
//! web preview, syntax-highlighted source, copy, download and open-in-browser.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::Value;

use crate::app::{AppEvent, Root};
use crate::artifacts::{
    self, Artifact, ArtifactKind, ArtifactTab, MessageSegment, PendingArtifact,
};
use crate::open::open_path;
use crate::model::ArtifactBuildDraft;
use crate::runtime::runtime;
use crate::theme::Palette;
use crate::ui::chat::{render_streaming_text, with_alpha};
use crate::ui::markdown_view::render_markdown;
use crate::ui::motion;
use crate::ui::selectable_text::SelectableRichText;
use crate::ui::widgets;

const PREVIEW_WINDOW_W: u32 = 1200;
const PREVIEW_WINDOW_H: u32 = 820;
/// Monotonic generation for preview files, so two concurrent renders can never
/// write the same PNG.
static PREVIEW_GEN: AtomicU64 = AtomicU64::new(1);

/// Result of the headless-browser preview render for HTML/SVG artifacts.
#[derive(Clone, Debug)]
pub enum ArtifactPreview {
    Loading,
    Ready(PathBuf),
    Failed(String),
}

/// Geometry/layout facts the inline artifact cards need while rendering:
/// the message-body width, the vertical band of the chat that is not covered
/// by the floating header or composer, and whether an interactive WebView2 may
/// be shown for this chat (hidden while an overlay panel covers the thread).
#[derive(Clone, Copy, Debug)]
pub struct InlineArtifactLayout {
    pub width: f32,
    pub clip_top: f32,
    pub clip_bottom: f32,
    pub allow_webview: bool,
}

/// The artifact currently open in the right-hand panel.
#[derive(Clone, Debug)]
pub struct OpenArtifact {
    pub key: String,
    pub chat_key: String,
    pub tab: ArtifactTab,
    pub artifact: Artifact,
    pub seq: u64,
}

pub fn artifact_key(chat_key: &str, msg_idx: usize, artifact_idx: usize) -> String {
    format!("{chat_key}:{msg_idx}:{artifact_idx}")
}

fn safe_id(key: &str) -> String {
    key.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn kind_icon(kind: ArtifactKind) -> IconName {
    match kind {
        ArtifactKind::Document => IconName::FileText,
        ArtifactKind::Spreadsheet => IconName::FileSpreadsheet,
        ArtifactKind::Chart => IconName::ChartColumn,
        ArtifactKind::Code => IconName::FileCode,
        ArtifactKind::Web => IconName::Globe,
        ArtifactKind::Svg => IconName::Image,
        ArtifactKind::Mermaid => IconName::Workflow,
        ArtifactKind::React => IconName::Component,
    }
}

fn kind_accent(kind: ArtifactKind, p: &Palette) -> Rgba {
    match kind {
        ArtifactKind::Document => p.chart_1,
        ArtifactKind::Spreadsheet => p.chart_3,
        ArtifactKind::Chart => p.chart_5,
        ArtifactKind::Code => p.chart_1,
        ArtifactKind::Web => p.chart_2,
        ArtifactKind::Svg => p.chart_4,
        ArtifactKind::Mermaid => p.chart_5,
        ArtifactKind::React => p.chart_1,
    }
}

fn card_hover_bg(p: &Palette) -> Rgba {
    if p.is_dark { p.paper_soft } else { p.paper_sunken }
}

fn selectable_copy_icon(copied: bool, p: &Palette) -> AnyElement {
    if copied {
        widgets::icon(IconName::Check, p.success, 14.)
    } else {
        widgets::icon(IconName::Copy, p.ink_muted, 14.)
    }
}

// ---------------------------------------------------------------------------
// Message body: markdown + artifact cards (settled and streaming)
// ---------------------------------------------------------------------------

/// Renders an assistant message: ordinary markdown mixed with artifact cards,
/// replacing the raw markdown renderer when the reply contains artifacts.
pub fn render_message_body(
    root: &Root,
    chat_key: &str,
    msg_idx: usize,
    streaming: bool,
    text: &str,
    layout: InlineArtifactLayout,
    p: &Palette,
    prefix: &str,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    // ```ui choices answer only in the newest finished reply.
    crate::ui::ui_blocks_view::set_choices_live(
        !streaming
            && !root.is_chat_streaming(chat_key)
            && root.chats.get(chat_key).is_none_or(|c| c.messages.len() == msg_idx + 1),
    );
    if streaming {
        let (segments, pending) = artifacts::split_streaming(text);
        let has_artifacts = segments.iter().any(|s| matches!(s, MessageSegment::Artifact { .. }));
        if !has_artifacts && pending.is_none() {
            return render_streaming_text(text, p, prefix);
        }
        let last_seg = segments.len();
        let mut col = div().flex().flex_col().w_full();
        for (si, seg) in segments.into_iter().enumerate() {
            let is_last = si + 1 == last_seg && pending.is_none();
            match seg {
                MessageSegment::Markdown(md) => {
                    let el = render_streaming_text(&md, p, &format!("{prefix}_s{si}"));
                    col = col.child(if is_last {
                        el
                    } else {
                        div().w_full().mb(px(14.)).child(el).into_any_element()
                    });
                }
                MessageSegment::Artifact { artifact, index } => {
                    col = col.child(render_artifact_card(
                        root, chat_key, msg_idx, index, &artifact, layout, p, window, cx,
                    ));
                }
            }
        }
        if let Some(pending) = pending {
            col = col.child(render_pending_card(&pending, p));
        }
        return col.into_any_element();
    }

    let segments = artifacts::split_message(text);
    if segments.len() == 1 {
        if let MessageSegment::Markdown(md) = &segments[0] {
            let copied_key = root.copied_key();
            return render_markdown(md, p, prefix, copied_key, window, cx);
        }
    }
    let total = segments.len();
    let mut col = div().flex().flex_col().w_full();
    for (si, seg) in segments.into_iter().enumerate() {
        let last = si + 1 == total;
        match seg {
            MessageSegment::Markdown(md) => {
                let copied_key = root.copied_key();
                let el = render_markdown(&md, p, &format!("{prefix}_s{si}"), copied_key, window, cx);
                col = col.child(if last {
                    el
                } else {
                    // The markdown renderer drops the last block's bottom margin;
                    // restore the paragraph rhythm before the next artifact card.
                    div().w_full().mb(px(16.)).child(el).into_any_element()
                });
            }
            MessageSegment::Artifact { artifact, index } => {
                col = col.child(render_artifact_card(
                    root, chat_key, msg_idx, index, &artifact, layout, p, window, cx,
                ));
            }
        }
    }
    col.into_any_element()
}

/// Compact card used for code-only artifacts (and anything without a rendered
/// preview). Preview-capable artifacts use [`render_inline_artifact_card`].
fn render_compact_artifact_card(
    root: &Root,
    chat_key: &str,
    msg_idx: usize,
    art_idx: usize,
    artifact: &Artifact,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let key = artifact_key(chat_key, msg_idx, art_idx);
    let sid = safe_id(&key);
    let selected = root.artifact_open.as_ref().is_some_and(|o| o.key == key);
    let feel = motion::Feel::new(motion::key("artifact.card", key.clone()), window, cx);
    let fx = feel.sample(window, cx);
    let accent = kind_accent(artifact.kind, p);
    let rest_bg = if selected { p.paper_sunken } else { p.paper_raised };
    let bg = motion::mix(rest_bg, card_hover_bg(p), fx.hover);
    let rest_border = if selected { p.ink_muted.opacity(0.55) } else { p.line };
    let border = motion::mix(rest_border, p.line_strong, fx.hover).to_rgb();
    let icon_bg = motion::mix(accent.opacity(0.13), accent.opacity(0.20), fx.hover);

    let title = artifact.title.clone();
    let subtitle = artifact.subtitle();
    let action_text = if selected { "Viewing" } else { "Open" };
    let art_for_click = artifact.clone();
    let chat_key_owned = chat_key.to_string();
    let trailing_icon = if selected { IconName::PanelRightClose } else { IconName::PanelRight };
    let trailing_color: Rgba = if selected { p.ink } else { motion::mix_rgb(p.ink_muted, p.ink, fx.hover) };

    div()
        .w_full()
        .my(px(8.))
        .child(
            div()
                .id(SharedString::from(format!("artcard_{sid}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .w_full()
                .px(px(13.))
                .py(px(11.))
                .rounded(px(14.))
                .border_1()
                .border_color(border)
                .bg(bg)
                .opacity(fx.press_opacity())
                .cursor_pointer()
                .shadow_sm()
                .on_hover(feel.on_hover())
                .on_mouse_down(MouseButton::Left, feel.on_down())
                .on_mouse_up(MouseButton::Left, feel.on_up())
                .on_mouse_up_out(MouseButton::Left, feel.on_up())
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    this.open_artifact(&chat_key_owned, msg_idx, art_idx, art_for_click.clone(), cx);
                }))
                // Kind tile
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(38.))
                        .rounded(px(10.))
                        .bg(icon_bg)
                        .child(widgets::icon(kind_icon(artifact.kind), accent, 18.)),
                )
                // Title + metadata
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(2.))
                        .child(
                            div()
                                .w_full()
                                .text_size(px(13.5))
                                .line_height(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(title),
                        )
                        .child(
                            div()
                                .w_full()
                                .text_size(px(11.5))
                                .line_height(px(16.))
                                .text_color(p.ink_muted)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(subtitle),
                        ),
                )
                // Trailing affordance
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(trailing_color)
                                .whitespace_nowrap()
                                .child(action_text),
                        )
                        .child(widgets::icon(trailing_icon, trailing_color, 14.)),
                ),
        )
        .with_animation(
            SharedString::from(format!("artcard_in_{sid}")),
            Animation::new(Duration::from_millis(260)).with_easing(motion::ease_smooth),
            |d: Div, t| d.opacity(t).relative().top(px(4.0 * (1.0 - t))),
        )
        .into_any_element()
}

/// Preview-capable artifacts render as a full inline card in the chat (rendered
/// page / document / chart / table / diagram) instead of a one-line row; code
/// stays compact.
#[allow(clippy::too_many_arguments)]
fn render_artifact_card(
    root: &Root,
    chat_key: &str,
    msg_idx: usize,
    art_idx: usize,
    artifact: &Artifact,
    layout: InlineArtifactLayout,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    if artifact.kind.has_preview() {
        render_inline_artifact_card(root, chat_key, msg_idx, art_idx, artifact, layout, p, window, cx)
    } else {
        render_compact_artifact_card(root, chat_key, msg_idx, art_idx, artifact, p, window, cx)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_inline_artifact_card(
    root: &Root,
    chat_key: &str,
    msg_idx: usize,
    art_idx: usize,
    artifact: &Artifact,
    layout: InlineArtifactLayout,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let key = artifact_key(chat_key, msg_idx, art_idx);
    let sid = safe_id(&key);

    // Rendered content only — no header bar, no Open button, and no framing
    // card around the content. Interactive HTML/SVG pages are embedded live
    // (WebView2) directly on the chat surface (their background is the chat's
    // paper color); native previews and the static fallback open the full
    // artifact panel when clicked.
    let body_click_art = artifact.clone();
    let body_click_ck = chat_key.to_string();
    let open_body_panel = move |this: &mut Root, _ev: &ClickEvent, _w: &mut Window, cx: &mut Context<Root>| {
        this.open_artifact(&body_click_ck, msg_idx, art_idx, body_click_art.clone(), cx);
    };
    let body_click_id: SharedString = format!("artinline_preview_{sid}").into();

    let mut body = div()
        .id(body_click_id)
        .relative()
        .w_full()
        .cursor_pointer()
        .on_click(cx.listener(open_body_panel));

    match artifact.kind {
        ArtifactKind::Web | ArtifactKind::Svg => {
            root.request_inline_preview(&key, artifact);
            let img_w = (layout.width - 2.0).max(200.0);
            let default_h = (img_w * PREVIEW_WINDOW_H as f32 / PREVIEW_WINDOW_W as f32).round().max(140.0);
            // The embedded page reports how much vertical room its real layout
            // needs; until then (or if WebView2 is unavailable) use the default
            // page aspect for the static screenshot / skeleton.
            let img_h = root
                .artifact_webviews
                .measured_height(&key)
                .map(|h| h.max(140.0))
                .unwrap_or(default_h);
            let inner: AnyElement = match root.artifact_previews.get(&key) {
                Some(ArtifactPreview::Ready(path)) => {
                    let path = path.clone();
                    div()
                        .w_full()
                        .h(px(img_h))
                        .child(
                            img(PathBuf::from(path))
                                .w_full()
                                .h(px(img_h))
                                .object_fit(ObjectFit::Cover),
                        )
                        .with_animation(
                            SharedString::from(format!("artinline_reveal_{sid}")),
                            Animation::new(Duration::from_millis(280)).with_easing(motion::ease_smooth),
                            |d: Div, t| d.opacity(t),
                        )
                        .into_any_element()
                }
                Some(ArtifactPreview::Failed(err)) => {
                    let err = err.clone();
                    let fail_h = img_h.min(170.0).max(120.0);
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(5.))
                        .w_full()
                        .h(px(fail_h))
                        .px(px(24.))
                        .bg(p.paper)
                        .child(widgets::icon(IconName::TriangleAlert, p.warning, 20.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child("Preview unavailable"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.ink_muted)
                                .text_center()
                                .whitespace_normal()
                                .child(err),
                        )
                        .into_any_element()
                }
                _ => inline_preview_skeleton(p, img_h, img_w, &sid),
            };
            body = body.bg(p.paper).child(inner);

            // Interactive layer: a native WebView2 child window covers the
            // preview body edge-to-edge. Its window region is clipped to the
            // chat's visible band, so the floating header/composer stay on top
            // while scrolling. No frame/background is drawn around it: the page
            // background is zWork's chat paper color, so it sits cleanly on the
            // conversation surface.
            #[cfg(target_os = "windows")]
            {
                if let Some(url) = live_webview_url(artifact, &root.artifact_cache_dir()) {
                    let wv = root.artifact_webviews.clone();
                    let canvas_key = key.clone();
                    let clip_top = layout.clip_top;
                    let clip_bottom = layout.clip_bottom;
                    let allow = layout.allow_webview;
                    let dark = p.is_dark;
                    let bg = rgba_bytes(p.paper);
                    let overlay = canvas(
                        |_bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| {},
                        move |bounds: Bounds<Pixels>, _state: (), window: &mut Window, _cx: &mut App| {
                            let scale = window.scale_factor();
                            let to_px = |v: f32| (v * scale).round() as i32;
                            let left = to_px(bounds.left().as_f32());
                            let top = to_px(bounds.top().as_f32());
                            let right = to_px(bounds.right().as_f32());
                            let bottom = to_px(bounds.bottom().as_f32());
                            let viewport = window.viewport_size();
                            let clip = (0, to_px(clip_top), to_px(viewport.width.as_f32()), to_px(clip_bottom));
                            // No rounded window region: the page blends straight
                            // into the chat, so clipping is a plain rectangle.
                            wv.layout(&canvas_key, &url, (left, top, right, bottom), clip, 0, dark, bg, 255, allow);
                        },
                    )
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .size_full();
                    body = body.child(overlay);
                }
            }
        }
        ArtifactKind::Document => {
            let fade = linear_gradient(
                180.0,
                linear_color_stop(with_alpha(p.paper, 0.0), 0.0),
                linear_color_stop(with_alpha(p.paper, 0.96), 1.0),
            );
            body = body
                .max_h(px(380.))
                .overflow_hidden()
                .child(render_document_preview(root, artifact, &sid, p, window, cx))
                .child(
                    div()
                        .absolute()
                        .bottom(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .h(px(48.))
                        .bg(fade),
                );
        }
        ArtifactKind::Spreadsheet => {
            let fade = linear_gradient(
                180.0,
                linear_color_stop(with_alpha(p.paper, 0.0), 0.0),
                linear_color_stop(with_alpha(p.paper, 0.96), 1.0),
            );
            body = body
                .max_h(px(310.))
                .overflow_hidden()
                .child(render_sheet_preview(artifact, &sid, p))
                .child(
                    div()
                        .absolute()
                        .bottom(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .h(px(44.))
                        .bg(fade),
                );
        }
        ArtifactKind::Chart => {
            body = body.child(render_chart_preview(artifact, &sid, p));
        }
        ArtifactKind::Mermaid => {
            let fade = linear_gradient(
                180.0,
                linear_color_stop(with_alpha(p.paper, 0.0), 0.0),
                linear_color_stop(with_alpha(p.paper, 0.96), 1.0),
            );
            body = body
                .max_h(px(380.))
                .overflow_hidden()
                .child(render_mermaid_preview(artifact, &sid, p))
                .child(
                    div()
                        .absolute()
                        .bottom(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .h(px(48.))
                        .bg(fade),
                );
        }
        _ => {}
    }

    div()
        .w_full()
        .my(px(12.))
        .child(body)
        .with_animation(
            SharedString::from(format!("artinline_in_{sid}")),
            Animation::new(Duration::from_millis(280)).with_easing(motion::ease_smooth),
            |d: Div, t| d.opacity(t).relative().top(px(5.0 * (1.0 - t))),
        )
        .into_any_element()
}

/// Quiet page-shaped loading placeholder for inline HTML/SVG previews while
/// the headless browser renders the first screenshot.
fn inline_preview_skeleton(p: &Palette, height: f32, width: f32, sid: &str) -> AnyElement {
    let inner_w = (width - 44.0).max(120.0);
    let bar = |frac: f32, h: f32, color: Rgba| -> Div {
        div().w(px((inner_w * frac).max(24.0))).h(px(h)).rounded(px(4.)).bg(color)
    };
    let mut sk = div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .w_full()
        .h(px(height))
        .px(px(22.))
        .py(px(18.))
        .bg(p.paper)
        .child(bar(0.14, 8.0, p.overlay_selected))
        .child(bar(0.44, 15.0, p.overlay_selected))
        .child(bar(0.80, 7.0, p.overlay_hover))
        .child(bar(0.66, 7.0, p.overlay_hover));
    if height >= 250.0 {
        sk = sk.child(div().h(px(2.))).child(
            div()
                .flex()
                .flex_row()
                .gap(px(10.))
                .w_full()
                .child(div().flex_1().h(px(62.)).rounded(px(8.)).bg(p.overlay_hover))
                .child(div().flex_1().h(px(62.)).rounded(px(8.)).bg(p.overlay_hover))
                .child(div().flex_1().h(px(62.)).rounded(px(8.)).bg(p.overlay_hover)),
        );
    }
    sk.with_animation(
        SharedString::from(format!("artinline_loading_{sid}")),
        Animation::new(Duration::from_millis(1300)).repeat_synced().with_easing(|t| t),
        |d: Div, t| d.opacity(0.55 + 0.40 * (t * std::f32::consts::PI).sin()),
    )
    .into_any_element()
}

fn render_pending_card(pending: &PendingArtifact, p: &Palette) -> AnyElement {
    let accent = kind_accent(pending.kind, p);
    let kind_label = pending.kind.label().to_lowercase();
    let pulse = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .w_full()
        .px(px(13.))
        .py(px(11.))
        .rounded(px(14.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_raised)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(38.))
                .rounded(px(10.))
                .bg(accent.opacity(0.13))
                .child(widgets::icon(kind_icon(pending.kind), accent, 18.)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(format!("Creating “{}”", pending.title)),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .text_color(p.ink_muted)
                        .child(format!("Writing {kind_label}…")),
                ),
        );
    pulse
        .with_animation(
            SharedString::from(format!("artpending_{}", safe_id(&pending.title))),
            Animation::new(Duration::from_millis(1500))
                .repeat_synced()
                .with_easing(|t| t),
            |d: Div, t| d.opacity(0.62 + 0.38 * (t * std::f32::consts::PI).sin()),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Live-building card (create_artifact tool call still streaming)
// ---------------------------------------------------------------------------

/// Maps the tool call's partial `kind` field to an artifact kind. `None` while
/// the model hasn't emitted enough of the arguments yet.
fn draft_kind(draft: &ArtifactBuildDraft) -> Option<ArtifactKind> {
    let k = draft.kind.trim().to_ascii_lowercase();
    let lang = draft.language.trim().to_ascii_lowercase();
    match k.as_str() {
        "doc" | "document" | "markdown" | "md" => Some(ArtifactKind::Document),
        "sheet" | "spreadsheet" | "table" | "csv" | "tsv" => Some(ArtifactKind::Spreadsheet),
        "graph" | "chart" => Some(ArtifactKind::Chart),
        "diagram" | "mermaid" | "flow" | "flowchart" => Some(ArtifactKind::Mermaid),
        "code" | "script" | "react" | "jsx" | "tsx" => Some(ArtifactKind::Code),
        "svg" => Some(ArtifactKind::Svg),
        "preview" | "html" | "web" | "page" | "html_page" => {
            if lang == "svg" {
                Some(ArtifactKind::Svg)
            } else {
                Some(ArtifactKind::Web)
            }
        }
        "" => match lang.as_str() {
            "svg" => Some(ArtifactKind::Svg),
            "html" | "htm" => Some(ArtifactKind::Web),
            "md" | "markdown" => Some(ArtifactKind::Document),
            "mermaid" => Some(ArtifactKind::Mermaid),
            _ => None,
        },
        _ => Some(ArtifactKind::Code),
    }
}

fn drafting_artifact(draft: &ArtifactBuildDraft, kind: ArtifactKind) -> Artifact {
    let language = match kind {
        ArtifactKind::Web => "html".to_string(),
        ArtifactKind::Svg => "svg".to_string(),
        ArtifactKind::Document => "markdown".to_string(),
        ArtifactKind::Spreadsheet => "tsv".to_string(),
        ArtifactKind::Chart => "json".to_string(),
        ArtifactKind::Mermaid => "mermaid".to_string(),
        _ => {
            if draft.language.trim().is_empty() {
                "text".to_string()
            } else {
                draft.language.clone()
            }
        }
    };
    Artifact {
        title: draft.title.clone(),
        kind,
        language,
        content: draft.content.clone(),
        filename: String::new(),
    }
}

fn building_bottom_fade(p: &Palette) -> AnyElement {
    let fade = linear_gradient(
        180.0,
        linear_color_stop(with_alpha(p.paper, 0.0), 0.0),
        linear_color_stop(with_alpha(p.paper, 1.0), 1.0),
    );
    div()
        .absolute()
        .bottom(px(0.))
        .left(px(0.))
        .right(px(0.))
        .h(px(48.))
        .bg(fade)
        .into_any_element()
}

fn building_skeleton(sid: &str, accent: Rgba, p: &Palette) -> AnyElement {
    let widths = [220.0f32, 420.0, 360.0, 300.0, 390.0, 240.0];
    let mut col = div().flex().flex_col().gap(px(11.)).w_full().px(px(16.)).py(px(16.));
    for (i, w) in widths.iter().enumerate() {
        let bar = if i == 0 {
            div().h(px(16.)).w(px(*w * 0.7)).rounded(px(6.)).bg(with_alpha(accent, 0.28))
        } else {
            div().h(px(10.)).w(px(*w)).max_w(relative(1.0)).rounded(px(5.)).bg(p.paper_sunken)
        };
        col = col.child(bar);
    }
    col.with_animation(
        SharedString::from(format!("artbuild_skel_{sid}")),
        Animation::new(Duration::from_millis(1400))
            .repeat_synced()
            .with_easing(|t| t),
        |d: Div, t| d.opacity(0.45 + 0.45 * (t * std::f32::consts::PI).sin()),
    )
    .into_any_element()
}

/// Syntax-highlighted streaming source preview. Shows the most recent lines
/// (tail) so the canvas scrolls with the content as it is being written.
fn building_code_preview(content: &str, language: &str, p: &Palette) -> AnyElement {
    let raw_lines: Vec<&str> = content.lines().map(|l| l.trim_end_matches('\r')).collect();
    let total = raw_lines.len();
    let max_lines = 11usize;
    let start = total.saturating_sub(max_lines);
    let shown: Vec<&str> = if total == 0 { vec![""] } else { raw_lines[start..].to_vec() };
    let mut col = div().flex().flex_col().w_full().px(px(14.)).py(px(12.));
    for (i, line) in shown.iter().enumerate() {
        let number = start + i + 1;
        let is_last = i + 1 == shown.len();
        let display = if is_last { format!("{line}▍") } else { (*line).to_string() };
        let runs = highlight_line(&display, language, p);
        let row = div()
            .flex()
            .flex_row()
            .items_start()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .w(px(36.))
                    .pr(px(10.))
                    .font_family("Consolas")
                    .text_size(px(11.))
                    .line_height(px(20.))
                    .text_color(p.ink_faint)
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .font_family("Consolas")
                    .text_size(px(12.5))
                    .line_height(px(20.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(p.ink_soft)
                    .child(StyledText::new(display).with_runs(runs)),
            );
        col = col.child(row);
    }
    let fade = linear_gradient(
        180.0,
        linear_color_stop(with_alpha(p.paper, 1.0), 0.0),
        linear_color_stop(with_alpha(p.paper, 0.0), 1.0),
    );
    div()
        .relative()
        .w_full()
        .child(col)
        .child(div().absolute().top(px(0.)).left(px(0.)).right(px(0.)).h(px(22.)).bg(fade))
        .into_any_element()
}

/// Snaps a partial snapshot cut to a line boundary where possible so a live
/// preview never ends mid-tag or mid-CSS token (a huge single line keeps the
/// raw character cut).
fn building_snapshot_cut(content: &str, snapshot_chars: usize) -> usize {
    let raw = content
        .char_indices()
        .nth(snapshot_chars)
        .map(|(i, _)| i)
        .unwrap_or(content.len());
    if let Some(nl) = content[..raw].rfind('\n') {
        let line_cut = nl + 1;
        if line_cut >= raw.saturating_sub(240) {
            return line_cut;
        }
    }
    raw
}

/// Whether a partial HTML/SVG snapshot can paint real content. A prefix that
/// is still inside `<style>`/`<script>` swallows the rest of the document, and
/// a page with no body content yet renders empty — both leave the live card
/// looking blank when the WebView covers the streaming source preview. In
/// those cases the snapshot is skipped and the source preview stays visible.
fn partial_snapshot_is_renderable(snapshot: &str, kind: ArtifactKind) -> bool {
    let lower = snapshot.to_ascii_lowercase();
    match kind {
        ArtifactKind::Svg => {
            if !lower.contains("<svg") {
                return false;
            }
        }
        ArtifactKind::Web => {
            if lower.contains("<html") || lower.contains("<!doctype") {
                let Some(body_at) = lower.find("<body") else {
                    return false;
                };
                let Some(gt) = lower[body_at..].find('>') else {
                    return false;
                };
                let mut rest = lower[body_at + gt + 1..].trim();
                loop {
                    let next = rest
                        .trim_end_matches("</html>")
                        .trim_end_matches("</body>")
                        .trim();
                    if next.len() == rest.len() {
                        break;
                    }
                    rest = next;
                }
                if rest.is_empty() {
                    return false;
                }
            }
        }
        _ => return false,
    }
    if let Some(style_at) = lower.rfind("<style") {
        if !lower[style_at..].contains("</style") {
            return false;
        }
    }
    if let Some(script_at) = lower.rfind("<script") {
        if !lower[script_at..].contains("</script") {
            return false;
        }
    }
    true
}

/// Writes a throttled partial snapshot of a streaming HTML/SVG artifact to the
/// cache dir and returns its file URL. Reloads only every ~400 chars so the
/// embedded live preview fills in progressively without per-token churn.
#[cfg(target_os = "windows")]
fn building_webview_url(root: &Root, key: &str, draft: &ArtifactBuildDraft, kind: ArtifactKind) -> Option<String> {
    let content = draft.content.as_str();
    if content.trim().is_empty() {
        return None;
    }
    let lower = content.to_ascii_lowercase();
    if kind == ArtifactKind::Svg && !lower.contains("<svg") {
        return None;
    }
    if kind == ArtifactKind::Web && !(lower.contains("<html") || lower.contains("<!doctype") || lower.contains("<body") || content.len() > 400) {
        return None;
    }
    let total_chars = content.chars().count();
    let snapshot_chars = (total_chars / 400) * 400;
    if snapshot_chars == 0 {
        return None;
    }
    let cache_dir = root.artifact_cache_dir();
    let id = stable_hash(key);
    let path = cache_dir.join(format!("build_{id:016x}.html"));
    let url_for = |chars: usize| format!("{}?v={}", file_url(&path), chars);
    let written_before = root.artifact_build_written.borrow().get(key).copied();

    let cut_byte = building_snapshot_cut(content, snapshot_chars);
    let snapshot = &content[..cut_byte];
    // Not renderable yet (still in <head>/<style>/<script>, or no body
    // content): keep the last good snapshot on screen, or no WebView at all so
    // the native streaming source preview shows instead of a blank card.
    if !partial_snapshot_is_renderable(snapshot, kind) {
        return written_before.filter(|_| path.exists()).map(url_for);
    }

    let needs_write = written_before != Some(snapshot_chars) || !path.exists();
    if needs_write {
        std::fs::create_dir_all(&cache_dir).ok()?;
        let partial = Artifact {
            title: draft.title.clone(),
            kind,
            language: if kind == ArtifactKind::Svg { "svg".into() } else { "html".into() },
            content: snapshot.to_string(),
            filename: String::new(),
        };
        std::fs::write(&path, html_document(&partial)).ok()?;
        root.artifact_build_written.borrow_mut().insert(key.to_string(), snapshot_chars);
    }
    Some(url_for(snapshot_chars))
}

/// Live-building card shown in place of the thinking placeholder while a
/// `create_artifact` tool call is still streaming its arguments. Built pages
/// fill in live inside the embedded preview, documents/tables/charts/diagrams
/// render with the native previews, and code/raw source streams the latest
/// lines with syntax highlighting. The finished artifact card replaces it.
pub fn render_artifact_building(
    root: &Root,
    chat_key: &str,
    msg_idx: usize,
    draft: &ArtifactBuildDraft,
    layout: InlineArtifactLayout,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let kind = draft_kind(draft);
    let label = kind.map(|k| k.label()).unwrap_or("Artifact");
    let accent = kind.map(|k| kind_accent(k, p)).unwrap_or(p.accent);
    let icon = kind.map(kind_icon).unwrap_or(IconName::Sparkles);
    let sid = format!("build_{}_{}_{}", safe_id(chat_key), msg_idx, safe_id(&draft.id));
    let title = if draft.title.trim().is_empty() {
        "Building artifact".to_string()
    } else {
        draft.title.clone()
    };
    let lines = draft.content.lines().count();
    let subtitle = if draft.content.trim().is_empty() {
        format!("{label} · Starting")
    } else {
        format!("{label} · {} line{}", lines.max(1), if lines == 1 { "" } else { "s" })
    };

    let dot = div()
        .flex_none()
        .size(px(7.))
        .rounded_full()
        .bg(accent)
        .with_animation(
            SharedString::from(format!("artbuild_dot_{sid}")),
            Animation::new(Duration::from_millis(1100))
                .repeat_synced()
                .with_easing(|t| t),
            |d: Div, t| d.opacity(0.30 + 0.70 * (t * std::f32::consts::PI).sin().abs()),
        );
    let status_label = div()
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink_muted)
        .child("Building")
        .with_animation(
            SharedString::from(format!("artbuild_lbl_{sid}")),
            Animation::new(Duration::from_millis(1600))
                .repeat_synced()
                .with_easing(|t| t),
            |d: Div, t| d.opacity(0.55 + 0.45 * (t * std::f32::consts::PI).sin()),
        );
    let status = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_none()
        .child(dot)
        .child(status_label);

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(11.))
        .w_full()
        .px(px(13.))
        .py(px(10.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(36.))
                .rounded(px(10.))
                .bg(with_alpha(accent, 0.14))
                .child(widgets::icon(icon, accent, 18.)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(
                    div()
                        .w_full()
                        .text_size(px(13.5))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(title),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .text_color(p.ink_muted)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(subtitle),
                ),
        )
        .child(status);

    let body_h = 264.0f32;
    let mut body = div()
        .relative()
        .w_full()
        .h(px(body_h))
        .bg(p.paper)
        .overflow_hidden();

    let preview: AnyElement = if draft.content.trim().is_empty() {
        building_skeleton(&sid, accent, p)
    } else {
        match kind {
            Some(ArtifactKind::Document) => {
                let partial = drafting_artifact(draft, ArtifactKind::Document);
                div()
                    .relative()
                    .w_full()
                    .h(px(body_h))
                    .overflow_hidden()
                    .child(render_document_preview(root, &partial, &sid, p, window, cx))
                    .child(building_bottom_fade(p))
                    .into_any_element()
            }
            Some(ArtifactKind::Spreadsheet) => {
                let partial = drafting_artifact(draft, ArtifactKind::Spreadsheet);
                div()
                    .relative()
                    .w_full()
                    .h(px(body_h))
                    .overflow_hidden()
                    .child(render_sheet_preview(&partial, &sid, p))
                    .child(building_bottom_fade(p))
                    .into_any_element()
            }
            Some(ArtifactKind::Chart) if parse_chart(&draft.content).is_some() => {
                let partial = drafting_artifact(draft, ArtifactKind::Chart);
                div()
                    .relative()
                    .w_full()
                    .h(px(body_h))
                    .overflow_hidden()
                    .child(render_chart_preview(&partial, &sid, p))
                    .child(building_bottom_fade(p))
                    .into_any_element()
            }
            Some(ArtifactKind::Mermaid) if !parse_mermaid(&draft.content).0.is_empty() => {
                let partial = drafting_artifact(draft, ArtifactKind::Mermaid);
                div()
                    .relative()
                    .w_full()
                    .h(px(body_h))
                    .overflow_hidden()
                    .child(render_mermaid_preview(&partial, &sid, p))
                    .child(building_bottom_fade(p))
                    .into_any_element()
            }
            Some(ArtifactKind::Web) | Some(ArtifactKind::Svg) => {
                let partial = drafting_artifact(draft, kind.unwrap());
                building_code_preview(&draft.content, &partial.language, p)
            }
            Some(ArtifactKind::Code) | Some(ArtifactKind::React) => {
                let partial = drafting_artifact(draft, ArtifactKind::Code);
                building_code_preview(&draft.content, &partial.language, p)
            }
            _ => {
                let lang = if draft.language.trim().is_empty() {
                    "text"
                } else {
                    draft.language.trim()
                };
                building_code_preview(&draft.content, lang, p)
            }
        }
    };
    body = body.child(preview);

    // Embedded live preview for pages/SVG (Windows): the partial HTML fills in
    // progressively, throttled to one reload per ~400 new characters.
    #[cfg(target_os = "windows")]
    {
        if matches!(kind, Some(ArtifactKind::Web) | Some(ArtifactKind::Svg)) {
            let wkey = format!("{chat_key}:{msg_idx}:build:{}", draft.id);
            let k = kind.unwrap();
            if let Some(url) = building_webview_url(root, &wkey, draft, k) {
                let wv = root.artifact_webviews.clone();
                let clip_top = layout.clip_top;
                let clip_bottom = layout.clip_bottom;
                let allow = layout.allow_webview;
                let dark = p.is_dark;
                let bg = rgba_bytes(p.paper);
                let overlay = canvas(
                    |_bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| {},
                    move |bounds: Bounds<Pixels>, _state: (), window: &mut Window, _cx: &mut App| {
                        let scale = window.scale_factor();
                        let to_px = |v: f32| (v * scale).round() as i32;
                        let left = to_px(bounds.left().as_f32());
                        let top = to_px(bounds.top().as_f32());
                        let right = to_px(bounds.right().as_f32());
                        let bottom = to_px(bounds.bottom().as_f32());
                        let viewport = window.viewport_size();
                        let clip = (0, to_px(clip_top), to_px(viewport.width.as_f32()), to_px(clip_bottom));
                        wv.layout(&wkey, &url, (left, top, right, bottom), clip, 14, dark, bg, 255, allow);
                    },
                )
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full();
                body = body.child(overlay);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (layout, root);
    }

    div()
        .w_full()
        .my(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .rounded(px(14.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_raised)
                .shadow_sm()
                .overflow_hidden()
                .child(header)
                .child(div().w_full().h(px(1.)).bg(p.line_soft))
                .child(body),
        )
        .with_animation(
            SharedString::from(format!("artbuild_in_{sid}")),
            Animation::new(Duration::from_millis(240)).with_easing(motion::ease_smooth),
            |d: Div, t| d.opacity(t).relative().top(px(4.0 * (1.0 - t))),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Root artifact actions
// ---------------------------------------------------------------------------

impl Root {
    pub fn open_artifact(
        &mut self,
        chat_key: &str,
        msg_idx: usize,
        art_idx: usize,
        artifact: Artifact,
        cx: &mut Context<Self>,
    ) {
        let key = artifact_key(chat_key, msg_idx, art_idx);
        let is_same = self.artifact_open.as_ref().is_some_and(|o| o.key == key);
        if !is_same {
            self.artifact_seq = self.artifact_seq.wrapping_add(1);
            let seq = self.artifact_seq;
            let tab = artifact.kind.default_tab();
            self.artifact_open = Some(OpenArtifact {
                key: key.clone(),
                chat_key: chat_key.to_string(),
                tab,
                artifact: artifact.clone(),
                seq,
            });
        }
        if artifact.kind.opens_in_browser() {
            self.ensure_artifact_preview(&key, &artifact);
        }
        // Opened from the Motes page (which renders replies with the same
        // inline previews): bring up the Chat view so the side panel that
        // shows the artifact is visible. Synthetic keys from job updates
        // aren't real chats, so they stay in place.
        if self.view != crate::app::View::Chat && self.chats.contains_key(chat_key) {
            self.stop_party_stream_on_exit(crate::app::View::Chat, cx);
            self.view = crate::app::View::Chat;
            self.active_chat_id = Some(chat_key.to_string());
            self.mote_profile_open = false;
            self.mote_menu_open = false;
        }
        cx.notify();
    }

    pub fn close_artifact(&mut self, cx: &mut Context<Self>) {
        if self.artifact_open.take().is_some() {
            cx.notify();
        }
    }

    pub fn set_artifact_tab(&mut self, tab: ArtifactTab, cx: &mut Context<Self>) {
        if let Some(open) = self.artifact_open.as_mut() {
            if open.tab != tab {
                open.tab = tab;
                cx.notify();
            }
        }
    }

    pub(crate) fn artifact_cache_dir(&self) -> PathBuf {
        self.prefs_path
            .parent()
            .map(|p| p.join("artifact-previews"))
            .unwrap_or_else(|| std::env::temp_dir().join("zwork-artifact-previews"))
    }

    /// Kicks off a headless-browser preview render without blocking. Safe to
    /// call from `&self` render code: `artifact_preview_pending` deduplicates
    /// requests, and the finished image arrives through `AppEvent::ArtifactPreview`.
    fn start_preview_task(&self, key: &str, artifact: &Artifact) {
        let cache_dir = self.artifact_cache_dir();
        let gen = PREVIEW_GEN.fetch_add(1, Ordering::Relaxed);
        let dark = self.palette.is_dark;
        let rendered = artifact.clone();
        let tx = self.tx.clone();
        let key = key.to_string();
        runtime().spawn(async move {
            let result = render_preview_png(&rendered, &cache_dir, gen, dark)
                .await
                .map(|path| path.to_string_lossy().to_string());
            let _ = tx.send(AppEvent::ArtifactPreview { key, result, dark }).await;
        });
    }

    /// Called while rendering an inline HTML/SVG artifact card: requests the
    /// preview once. Failed previews are not retried here (that would loop on
    /// every frame); opening the artifact retries explicitly.
    pub(crate) fn request_inline_preview(&self, key: &str, artifact: &Artifact) {
        if self.artifact_previews.contains_key(key) {
            return;
        }
        let first = self.artifact_preview_pending.borrow_mut().insert(key.to_string());
        if first {
            self.start_preview_task(key, artifact);
        }
    }

    /// Makes sure the panel has a preview: reuses a ready/loading inline render,
    /// or retries a failed/missing one.
    fn ensure_artifact_preview(&mut self, key: &str, artifact: &Artifact) {
        match self.artifact_previews.get(key) {
            Some(ArtifactPreview::Ready(_)) => return,
            Some(ArtifactPreview::Loading) => return,
            _ => {}
        }
        let already_pending = self.artifact_preview_pending.borrow().contains(key);
        self.artifact_previews.insert(key.to_string(), ArtifactPreview::Loading);
        if !already_pending {
            self.artifact_preview_pending.borrow_mut().insert(key.to_string());
            self.start_preview_task(key, artifact);
        }
    }

    fn save_artifact(&mut self, artifact: &Artifact, cx: &mut Context<Self>) {
        match export_artifact(artifact) {
            Ok(path) => {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("artifact").to_string();
                self.toast(format!("Saved {name} to Downloads"));
            }
            Err(e) => self.toast(format!("Couldn't save artifact: {e}")),
        }
        cx.notify();
    }

    fn open_artifact_in_browser(&mut self, artifact: &Artifact, cx: &mut Context<Self>) {
        match open_artifact_file(artifact, &self.artifact_cache_dir()) {
            Ok(()) => {}
            Err(e) => self.toast(format!("Couldn't open preview: {e}")),
        }
        cx.notify();
    }
}

// ---------------------------------------------------------------------------
// Artifact panel
// ---------------------------------------------------------------------------

pub fn render_panel(
    root: &Root,
    open: &OpenArtifact,
    width: f32,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let artifact = &open.artifact;
    let accent = kind_accent(artifact.kind, p);
    let key = open.key.clone();

    // Header: icon, title, close. Reserves 146px on the right for the caption
    // cluster floating over the pane's top-right corner.
    let close_key = key.clone();
    let header = div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .h(px(60.))
        .pl(px(16.))
        .pr(px(146.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(8.))
                .bg(accent.opacity(0.14))
                .child(widgets::icon(kind_icon(artifact.kind), accent, 15.)),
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
                        .w_full()
                        .text_size(px(13.5))
                        .line_height(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(artifact.title.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .text_size(px(11.))
                        .line_height(px(14.))
                        .text_color(p.ink_faint)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(artifact.subtitle()),
                ),
        )
        .child(
            div()
                .id("artifact_close")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(7.))
                .cursor_pointer()
                .text_color(p.ink_muted)
                .hover(move |s| s.bg(p.overlay_hover).text_color(p.ink))
                .active(move |s| s.opacity(0.72))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    let _ = &close_key;
                    this.close_artifact(cx);
                }))
                .child(widgets::icon(IconName::X, p.ink_muted, 16.)),
        );

    // Toolbar: preview/source tabs on the left, actions on the right.
    let mut toolbar = div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(14.))
        .pb(px(10.))
        .border_b_1()
        .border_color(p.line_soft);

    if artifact.kind.has_preview() {
        let tabs = [
            (ArtifactTab::Preview, artifact.kind.preview_tab_label()),
            (ArtifactTab::Code, artifact.kind.source_tab_label()),
        ];
        let mut seg = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(9.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper_sunken);
        for (tab, label) in tabs {
            let active = open.tab == tab;
            let tab_bg = if active { p.paper } else { p.paper_sunken };
            let tab_fg = if active { p.ink } else { p.ink_muted };
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("artifact_tab_{}", if tab == ArtifactTab::Preview { "preview" } else { "code" })))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .bg(tab_bg)
                    .text_size(px(12.))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(tab_fg)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .active(move |s| s.opacity(0.78))
                    .hover(move |s| if active { s } else { s.bg(p.overlay_hover).text_color(p.ink) })
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.set_artifact_tab(tab, cx);
                    }))
                    .child(label),
            );
        }
        toolbar = toolbar.child(seg);
    } else {
        toolbar = toolbar.child(
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink_soft)
                .child(widgets::icon(IconName::Code, p.ink_muted, 14.))
                .child("Source"),
        );
    }

    // Right-hand actions: copy, download, open in browser (pages/SVG).
    let copied = root.copied_key() == Some(format!("artifact:{key}:copy").as_str());
    let copy_icon = selectable_copy_icon(copied, p);
    let copy_text = artifact.content.clone();
    let copy_key = format!("artifact:{key}:copy");
    let download_artifact = artifact.clone();
    let mut actions = div().flex().flex_row().flex_none().items_center().gap(px(2.));
    actions = actions.child(
        div()
            .id("artifact_copy")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.7))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                let key = copy_key.clone();
                this.copy_feedback(&key, cx);
            }))
            .child(copy_icon),
    );
    actions = actions.child(
        div()
            .id("artifact_download")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.overlay_hover))
            .active(move |s| s.opacity(0.7))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                this.save_artifact(&download_artifact, cx);
            }))
            .child(widgets::icon(IconName::Download, p.ink_muted, 15.)),
    );
    if artifact.kind.opens_in_browser() {
        let open_art = artifact.clone();
        actions = actions.child(
            div()
                .id("artifact_open_browser")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.overlay_hover))
                .active(move |s| s.opacity(0.7))
                .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                    this.open_artifact_in_browser(&open_art, cx);
                }))
                .child(widgets::icon(IconName::ExternalLink, p.ink_muted, 15.)),
        );
    }
    toolbar = toolbar.child(actions);

    let content = render_panel_content(root, open, width, p, window, cx);

    div()
        .id("artifact_panel")
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .bg(p.paper)
        .border_l_1()
        .border_color(p.line)
        .overflow_hidden()
        // The panel owns the mouse over its bounds: in the narrow overlay
        // layout it covers the chat header, whose drag strip must not leak
        // through blank panel space.
        .occlude()
        .child(header)
        .child(toolbar)
        .child(
            div()
                .id(SharedString::from(format!("artifact_panel_scroll_{}", safe_id(&key))))
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .overflow_y_scroll()
                .child(content),
        )
        .with_animation(
            SharedString::from(format!("artifact_panel_in_{}", open.seq)),
            Animation::new(Duration::from_millis(260)).with_easing(motion::ease_smooth),
            |d: Stateful<Div>, t| d.opacity(t).relative().left(px(18.0 * (1.0 - t))),
        )
        .into_any_element()
}

fn render_panel_content(
    root: &Root,
    open: &OpenArtifact,
    panel_width: f32,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let artifact = &open.artifact;
    let key = &open.key;
    let sid = safe_id(key);

    if open.tab == ArtifactTab::Preview && artifact.kind.has_preview() {
        match artifact.kind {
            ArtifactKind::Document => render_document_preview(root, artifact, &sid, p, window, cx),
            ArtifactKind::Spreadsheet => render_sheet_preview(artifact, &sid, p),
            ArtifactKind::Chart => render_chart_preview(artifact, &sid, p),
            ArtifactKind::Mermaid => render_mermaid_preview(artifact, &sid, p),
            ArtifactKind::Web | ArtifactKind::Svg => {
                render_web_preview(root, open, panel_width, p, cx)
            }
            _ => render_code_view(artifact, &sid, p),
        }
    } else {
        render_code_view(artifact, &sid, p)
    }
}

// ---------------------------------------------------------------------------
// Document preview
// ---------------------------------------------------------------------------

fn render_document_preview(
    root: &Root,
    artifact: &Artifact,
    sid: &str,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> AnyElement {
    let copied_key = root.copied_key();
    let prefix = format!("artdoc_{sid}");
    div()
        .w_full()
        .px(px(14.))
        .py(px(14.))
        .child(
            div()
                .w_full()
                .rounded(px(14.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_sunken)
                .px(px(22.))
                .py(px(20.))
                .text_size(px(14.))
                .line_height(px(24.))
                .child(render_markdown(&artifact.content, p, &prefix, copied_key, window, cx)),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Code / source view with a lightweight syntax highlighter
// ---------------------------------------------------------------------------

fn render_code_view(artifact: &Artifact, sid: &str, p: &Palette) -> AnyElement {
    let lang = artifact.language.as_str();
    let lines: Vec<&str> = artifact.content.lines().map(|l| l.trim_end_matches('\r')).collect();
    let shown = if lines.is_empty() { vec![""] } else { lines };
    let mut col = div().flex().flex_col().w_full();
    for (i, line) in shown.iter().enumerate() {
        let number = i + 1;
        let row = if line.is_empty() {
            div()
                .flex()
                .flex_row()
                .items_start()
                .w_full()
                .child(line_number(number, p))
                .child(div().flex_1().min_w(px(0.)).h(px(20.)))
        } else {
            let runs = highlight_line(line, lang, p);
            div()
                .flex()
                .flex_row()
                .items_start()
                .w_full()
                .child(line_number(number, p))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .font_family("Consolas")
                        .text_size(px(12.5))
                        .line_height(px(20.))
                        .whitespace_normal()
                        .child(
                            SelectableRichText::new(
                                ElementId::Name(format!("art_code_{sid}_{i}").into()),
                                (*line).to_string(),
                            )
                            .with_runs(runs),
                        ),
                )
        };
        col = col.child(row);
    }
    div()
        .w_full()
        .px(px(14.))
        .py(px(14.))
        .child(
            div()
                .w_full()
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_sunken)
                .py(px(12.))
                .pr(px(12.))
                .pl(px(8.))
                .child(col),
        )
        .into_any_element()
}

fn line_number(n: usize, p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .w(px(40.))
        .pr(px(12.))
        .justify_end()
        .font_family("Consolas")
        .text_size(px(11.))
        .line_height(px(20.))
        .text_color(p.ink_faint)
        .child(n.to_string())
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tok {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    Func,
    Tag,
    Attr,
}

/// Whether a block in `raw_lang` has code to colour: prose-like blocks (text, logs, diffs, csv…) would only get wrong colours.
pub(crate) fn highlights(raw_lang: &str) -> bool {
    let lang = artifacts::normalize_lang(raw_lang);
    !keyword_list(&lang).is_empty() || matches!(lang.as_str(), "html" | "xml" | "svg" | "css" | "scss" | "less" | "json")
}

fn keyword_list(lang: &str) -> &'static [&'static str] {
    match lang {
        "javascript" | "typescript" | "jsx" | "tsx" => &[
            "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete",
            "do", "else", "export", "extends", "false", "finally", "for", "from", "function", "if", "import", "in",
            "instanceof", "let", "new", "null", "of", "return", "static", "super", "switch", "this", "throw", "true",
            "try", "typeof", "undefined", "var", "void", "while", "with", "yield", "interface", "type", "enum",
            "implements", "private", "public", "protected", "readonly", "as", "satisfies",
        ],
        "python" => &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
            "False", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not",
            "or", "pass", "raise", "return", "True", "try", "while", "with", "yield", "match", "case",
        ],
        "rust" => &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
            "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
            "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "Some", "None", "Ok",
            "Err",
        ],
        "go" => &[
            "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go",
            "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type",
            "var", "nil", "true", "false",
        ],
        "java" | "kotlin" | "csharp" | "swift" | "dart" | "scala" => &[
            "abstract", "as", "async", "await", "boolean", "break", "byte", "case", "catch", "char", "class", "const",
            "continue", "data", "default", "do", "double", "else", "enum", "extends", "false", "final", "finally", "float",
            "for", "fun", "func", "if", "implements", "import", "in", "int", "interface", "internal", "is", "let", "long",
            "namespace", "new", "null", "object", "override", "package", "private", "protected", "public", "return", "sealed",
            "short", "static", "struct", "super", "switch", "this", "throw", "throws", "trait", "true", "try", "typealias",
            "val", "var", "void", "when", "while",
        ],
        "c" | "cpp" => &[
            "auto", "bool", "break", "case", "catch", "char", "class", "const", "constexpr", "continue", "default", "delete",
            "do", "double", "else", "enum", "explicit", "false", "float", "for", "friend", "if", "inline", "int", "long",
            "namespace", "new", "nullptr", "operator", "private", "protected", "public", "return", "short", "signed", "sizeof",
            "static", "struct", "switch", "template", "this", "throw", "true", "try", "typedef", "typename", "unsigned",
            "using", "virtual", "void", "while",
        ],
        "ruby" => &[
            "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else", "elsif", "end", "ensure",
            "false", "for", "if", "in", "module", "next", "nil", "not", "or", "redo", "rescue", "retry", "return", "self",
            "super", "then", "true", "undef", "unless", "until", "when", "while", "yield",
        ],
        "php" => &[
            "abstract", "and", "array", "as", "break", "callable", "case", "catch", "class", "clone", "const", "continue",
            "declare", "default", "do", "echo", "else", "elseif", "empty", "enddeclare", "endfor", "endforeach", "endif",
            "endswitch", "endwhile", "enum", "extends", "false", "final", "finally", "fn", "for", "foreach", "function",
            "global", "if", "implements", "include", "instanceof", "interface", "isset", "match", "namespace", "new", "null",
            "or", "print", "private", "protected", "public", "readonly", "require", "return", "static", "switch", "throw",
            "trait", "true", "try", "use", "var", "while", "yield",
        ],
        "sql" => &[
            "SELECT", "FROM", "WHERE", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "ON", "GROUP", "BY", "ORDER", "HAVING",
            "LIMIT", "OFFSET", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "ALTER", "DROP",
            "INDEX", "VIEW", "AS", "AND", "OR", "NOT", "NULL", "IS", "IN", "LIKE", "BETWEEN", "CASE", "WHEN", "THEN", "ELSE",
            "END", "DISTINCT", "UNION", "ALL", "ASC", "DESC", "WITH", "RETURNING", "select", "from", "where", "join", "on",
        ],
        "bash" | "powershell" => &[
            "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "case", "esac", "function", "return",
            "export", "local", "echo", "exit", "set", "source", "param", "begin", "process", "foreach", "try", "catch",
            "finally", "throw", "function",
        ],
        "css" | "scss" | "less" => &["important", "from", "to", "and", "not", "only", "screen", "media", "import", "use", "mixin", "include", "extend"],
        "yaml" | "toml" => &["true", "false", "null", "yes", "no", "on", "off"],
        "mermaid" => &[
            "graph", "flowchart", "sequenceDiagram", "classDiagram", "stateDiagram", "erDiagram", "flowchart-v2", "subgraph",
            "end", "direction", "TB", "TD", "BT", "RL", "LR", "style", "classDef", "class", "click", "linkStyle",
        ],
        "json" => &["true", "false", "null"],
        _ => &[],
    }
}

fn comment_prefix_at(rest: &str, lang: &str) -> Option<usize> {
    match lang {
        "python" | "bash" | "powershell" | "yaml" | "toml" | "ruby" | "r" => {
            if rest.starts_with('#') { Some(1) } else { None }
        }
        "sql" | "lua" | "haskell" => {
            if rest.starts_with("--") || (lang == "haskell" && rest.starts_with("--")) { Some(2) } else { None }
        }
        "html" | "xml" | "svg" => {
            if rest.starts_with("<!--") { Some(4) } else { None }
        }
        "css" | "scss" | "less" => {
            if rest.starts_with("/*") { Some(2) } else if rest.starts_with("//") { Some(2) } else { None }
        }
        "mermaid" => {
            if rest.starts_with("%%") { Some(2) } else { None }
        }
        _ => {
            if rest.starts_with("//") { Some(2) } else { None }
        }
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || (c as u32) >= 0x80
}

pub(crate) fn highlight_line(line: &str, raw_lang: &str, p: &Palette) -> Vec<TextRun> {
    let lang = artifacts::normalize_lang(raw_lang);
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans: Vec<(usize, usize, Tok)> = Vec::new();
    let mut i = 0usize;

    let is_markup = matches!(lang.as_str(), "html" | "xml" | "svg");
    let is_json = lang == "json";
    let is_css = matches!(lang.as_str(), "css" | "scss" | "less");
    let keywords = keyword_list(&lang);
    let mut in_tag = false;
    let mut in_css_block = false;

    while i < len {
        let rest = &line[i..];
        // Comments
        if !is_markup && !in_css_block {
            if let Some(n) = comment_prefix_at(rest, &lang) {
                spans.push((i, len, Tok::Comment));
                let _ = n;
                break;
            }
        }
        if is_markup {
            if let Some(_) = comment_prefix_at(rest, &lang) {
                spans.push((i, len, Tok::Comment));
                break;
            }
        }
        let b = bytes[i];
        if is_markup {
            if !in_tag {
                if b == b'<' {
                    in_tag = true;
                    // Tag name right after `<` or `</`.
                    let mut j = i + 1;
                    if j < len && bytes[j] == b'/' {
                        j += 1;
                    }
                    if j < len && (bytes[j].is_ascii_alphabetic() || bytes[j] == b'!') {
                        let start = j;
                        while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b':' || bytes[j] == b'!') {
                            j += 1;
                        }
                        if j > start {
                            spans.push((i, start, Tok::Plain));
                            spans.push((start, j, Tok::Tag));
                            i = j;
                            continue;
                        }
                    }
                    i += 1;
                    continue;
                }
                // Text content: plain.
                i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                continue;
            } else {
                if b == b'>' {
                    in_tag = false;
                    // `/>`
                    if i > 0 && bytes[i - 1] == b'/' {
                        spans.push((i - 1, i, Tok::Tag));
                    }
                    i += 1;
                    continue;
                }
                if b == b'"' || b == b'\'' {
                    let (j, _) = scan_string(line, i, b);
                    spans.push((i, j, Tok::String));
                    i = j;
                    continue;
                }
                if b.is_ascii_alphabetic() || b == b'_' || b == b'@' {
                    let start = i;
                    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b':' || bytes[i] == b'_' || bytes[i] == b'@') {
                        i += 1;
                    }
                    let word = &line[start..i];
                    let mut k = i;
                    while k < len && bytes[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    let next = bytes.get(k).copied();
                    let tok = if next == Some(b'=') {
                        Tok::Attr
                    } else if word == "style" || word == "class" || word == "id" {
                        Tok::Attr
                    } else {
                        Tok::Func
                    };
                    spans.push((start, i, tok));
                    continue;
                }
                i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                continue;
            }
        }
        if is_css {
            if in_css_block {
                if rest.starts_with("*/") {
                    spans.push((i, i + 2, Tok::Comment));
                    i += 2;
                    in_css_block = false;
                } else {
                    let end_rel = rest.find("*/").unwrap_or(rest.len());
                    spans.push((i, i + end_rel, Tok::Comment));
                    i += end_rel;
                    if i >= len { break; }
                }
                continue;
            }
            if rest.starts_with("/*") {
                in_css_block = true;
                spans.push((i, i + 2, Tok::Comment));
                i += 2;
                continue;
            }
        }
        // Strings
        if b == b'"' || b == b'\'' || (b == b'`' && !is_json) {
            let (j, _) = scan_string(line, i, b);
            let after = line[j..].trim_start();
            let tok = if is_json && after.starts_with(':') { Tok::Attr } else { Tok::String };
            spans.push((i, j, tok));
            i = j;
            continue;
        }
        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_') {
                i += 1;
            }
            spans.push((start, i, Tok::Number));
            continue;
        }
        // Identifiers / keywords
        if b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b >= 0x80 {
            let start = i;
            while i < len {
                let c = line[i..].chars().next().unwrap_or(' ');
                if is_ident_char(c) {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            let word = &line[start..i];
            let mut k = i;
            while k < len && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            let is_call = bytes.get(k).copied() == Some(b'(');
            let tok = if keywords.contains(&word) {
                Tok::Keyword
            } else if is_call {
                Tok::Func
            } else if is_css && bytes.get(k).copied() == Some(b':') {
                Tok::Attr
            } else if word.chars().next().is_some_and(|c| c.is_uppercase()) && !is_css {
                Tok::Tag
            } else {
                Tok::Plain
            };
            if tok != Tok::Plain {
                spans.push((start, i, tok));
            }
            continue;
        }
        // CSS property-looking words directly before `:`.
        if is_css && (b.is_ascii_alphabetic() || b == b'-') {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
                i += 1;
            }
            if bytes.get(i).copied() == Some(b':') {
                spans.push((start, i, Tok::Attr));
            }
            continue;
        }
        i += rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }

    // Convert token spans into covering TextRuns (gaps are plain).
    spans.sort_by_key(|s| s.0);
    let mut runs: Vec<TextRun> = Vec::new();
    let mut pos = 0usize;
    let push_run = |seg_len: usize, tok: Tok, runs: &mut Vec<TextRun>| {
        if seg_len == 0 {
            return;
        }
        let (color, bold, italic) = match tok {
            Tok::Plain => (p.ink_soft, false, false),
            Tok::Keyword => (p.chart_5, true, false),
            Tok::String => (p.chart_3, false, false),
            Tok::Comment => (p.ink_muted, false, true),
            Tok::Number => (p.chart_2, false, false),
            Tok::Func => (p.chart_1, false, false),
            Tok::Tag => (p.chart_1, true, false),
            Tok::Attr => (p.chart_4, false, false),
        };
        // Chart colours are tuned for marks, not text: keep each token readable (4.5:1) on the code background.
        let color = crate::appearance::readable(p.paper_sunken, color, crate::appearance::TEXT);
        let mut f = font("Consolas");
        f.weight = if bold { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
        f.style = if italic { FontStyle::Italic } else { FontStyle::Normal };
        runs.push(TextRun {
            len: seg_len,
            font: f,
            color: color.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    };
    for (start, end, tok) in spans {
        let start = start.min(len);
        let end = end.min(len);
        if end <= start || end <= pos {
            continue;
        }
        let start = start.max(pos);
        if start > pos {
            push_run(start - pos, Tok::Plain, &mut runs);
        }
        push_run(end - start, tok, &mut runs);
        pos = end;
    }
    if pos < len {
        push_run(len - pos, Tok::Plain, &mut runs);
    }
    runs
}

/// Scans a quoted string starting at `start`; returns `(end_byte, closed)`.
fn scan_string(line: &str, start: usize, quote: u8) -> (usize, bool) {
    let bytes = line.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == quote {
            return (i + 1, true);
        }
        i += 1;
    }
    (bytes.len(), false)
}

// ---------------------------------------------------------------------------
// Spreadsheet preview
// ---------------------------------------------------------------------------

fn parse_delimited(content: &str, lang: &str) -> Vec<Vec<String>> {
    let first = content.lines().next().unwrap_or("");
    let delim = if lang == "tsv" {
        '\t'
    } else if lang == "csv" {
        ','
    } else if first.contains('\t') && !first.contains(',') {
        '\t'
    } else {
        ','
    };
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = content.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' && cell.is_empty() {
            in_quotes = true;
        } else if c == delim {
            row.push(cell.trim().to_string());
            cell.clear();
        } else if c == '\n' {
            row.push(cell.trim_end_matches('\r').trim().to_string());
            cell.clear();
            if row.iter().any(|c| !c.is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            cell.push(c);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell.trim().to_string());
        if row.iter().any(|c| !c.is_empty()) {
            rows.push(row);
        }
    }
    rows
}

fn render_sheet_preview(artifact: &Artifact, sid: &str, p: &Palette) -> AnyElement {
    let rows = parse_delimited(&artifact.content, &artifact.language);
    if rows.is_empty() {
        return div()
            .w_full()
            .px(px(14.))
            .py(px(14.))
            .child(empty_preview_card("This spreadsheet is empty.", p))
            .into_any_element();
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0).clamp(1, 24);
    let max_rows = 200usize;
    let total_rows = rows.len();
    let shown: Vec<&Vec<String>> = rows.iter().take(max_rows).collect();
    let col_width = |ci: usize| -> f32 {
        if ci == 0 {
            if cols <= 2 { 190.0 } else { 164.0 }
        } else {
            128.0
        }
    };

    let mut table = div().flex().flex_col().w(px((0..cols).map(col_width).sum::<f32>()));
    for (ri, row) in shown.iter().enumerate() {
        let header = ri == 0 && total_rows > 1;
        let mut r = div()
            .flex()
            .flex_row()
            .flex_none()
            .w_full()
            .when(header, |d| d.bg(p.paper_sunken))
            .when(!header && ri % 2 == 0, |d| d.bg(with_alpha(p.paper, 0.55)))
            .when(ri > 0, |d| d.border_t_1().border_color(p.line_soft));
        for ci in 0..cols {
            let text = row.get(ci).cloned().unwrap_or_default();
            r = r.child(
                div()
                    .flex()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .w(px(col_width(ci)))
                    .h(px(32.))
                    .px(px(10.))
                    .when(ci > 0, |d| d.border_l_1().border_color(p.line_soft))
                    .text_size(px(12.))
                    .font_weight(if header { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if header { p.ink } else { p.ink_soft })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(ci > 0, |d| d.font_family("Consolas"))
                    .text_ellipsis()
                    .child(text),
            );
        }
        table = table.child(r);
    }

    let mut out = div().w_full().px(px(14.)).py(px(14.)).flex().flex_col().gap(px(8.));
    out = out.child(
        div()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("art_sheet_scroll_{sid}")))
                    .w_full()
                    .overflow_x_scroll()
                    .child(table),
            ),
    );
    if total_rows > max_rows || rows.iter().any(|r| r.len() > cols) {
        out = out.child(
            div()
                .text_size(px(11.5))
                .text_color(p.ink_faint)
                .child(format!(
                    "Showing the first {} of {} rows and {} columns. Download the file for everything.",
                    max_rows, total_rows, cols
                )),
        );
    }
    out.into_any_element()
}

fn empty_preview_card(message: &str, p: &Palette) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w_full()
        .min_h(px(140.))
        .rounded(px(12.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_sunken)
        .px(px(16.))
        .text_size(px(12.5))
        .text_color(p.ink_muted)
        .child(message.to_string())
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Chart preview (bar/line/area/donut JSON from the ```chart block)
// ---------------------------------------------------------------------------

struct ChartSpec {
    chart_type: String,
    title: Option<String>,
    labels: Vec<String>,
    series: Vec<String>,
    values: Vec<Vec<f64>>,
}

fn number_from(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let cleaned: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+').collect();
            cleaned.parse::<f64>().ok()
        }
        _ => None,
    }
}

fn parse_chart(content: &str) -> Option<ChartSpec> {
    let root: Value = serde_json::from_str(content).ok()?;
    let chart_type = root.get("type").and_then(Value::as_str).unwrap_or("bar").to_ascii_lowercase();
    let title = root.get("title").and_then(Value::as_str).map(str::to_string);
    let data = root.get("data").and_then(Value::as_array)?;
    if data.is_empty() {
        return None;
    }
    let x_key = root
        .get("x")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            data.first().and_then(Value::as_object).and_then(|obj| {
                obj.iter()
                    .find(|(_, v)| v.is_string())
                    .map(|(k, _)| k.clone())
                    .or_else(|| obj.keys().next().cloned())
            })
        })
        .unwrap_or_else(|| "label".into());
    let mut series: Vec<String> = root
        .get("series")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    if series.is_empty() {
        if let Some(obj) = data.first().and_then(Value::as_object) {
            series = obj
                .iter()
                .filter(|(k, v)| **k != x_key && number_from(v).is_some())
                .map(|(k, _)| k.clone())
                .collect();
        }
    }
    if series.is_empty() {
        // Array-of-arrays form: first row of `data` holds labels, following rows hold values.
        if let Some(Value::Array(first)) = data.first() {
            series.push("Value".into());
            let labels: Vec<String> = first.iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect();
            let values: Vec<f64> = data.get(1).and_then(Value::as_array).map(|a| a.iter().filter_map(number_from).collect()).unwrap_or_default();
            if values.is_empty() {
                return None;
            }
            return Some(ChartSpec { chart_type, title, labels, series, values: vec![values] });
        }
        return None;
    }
    let mut labels: Vec<String> = Vec::new();
    let mut values: Vec<Vec<f64>> = vec![Vec::new(); series.len()];
    for (ri, row) in data.iter().enumerate().take(16) {
        let label = match row {
            Value::Object(obj) => obj
                .get(&x_key)
                .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                .unwrap_or_else(|| format!("{}", ri + 1)),
            _ => format!("{}", ri + 1),
        };
        labels.push(label);
        for (si, s) in series.iter().enumerate() {
            let val = row.get(s).and_then(number_from).unwrap_or(0.0);
            values[si].push(val);
        }
    }
    if labels.is_empty() || values.iter().all(|v| v.iter().all(|x| *x == 0.0)) {
        return None;
    }
    Some(ChartSpec { chart_type, title, labels, series, values })
}

fn compact_number(v: f64) -> String {
    let a = v.abs();
    if a >= 1_000_000_000.0 {
        format!("{:.1}B", v / 1_000_000_000.0)
    } else if a >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if a >= 10_000.0 {
        format!("{:.1}k", v / 1000.0)
    } else if (v.fract()).abs() > 0.005 {
        format!("{v:.1}")
    } else {
        format!("{v:.0}")
    }
}

fn series_color(i: usize, p: &Palette) -> Rgba {
    match i % 5 {
        0 => p.chart_1,
        1 => p.chart_2,
        2 => p.chart_3,
        3 => p.chart_4,
        _ => p.chart_5,
    }
}

fn render_chart_preview(artifact: &Artifact, sid: &str, p: &Palette) -> AnyElement {
    if let Some(mut spec) = crate::ui_blocks::parse_chart_spec(&artifact.content) {
        spec.title.get_or_insert_with(|| artifact.title.clone());
        return div().w_full().px(px(14.)).child(crate::ui::ui_blocks_view::render_chart(&spec, p)).into_any_element();
    }
    let Some(spec) = parse_chart(&artifact.content) else {
        return div()
            .w_full()
            .px(px(14.))
            .py(px(14.))
            .child(empty_preview_card("This chart's data couldn't be read. Open Source to see the raw JSON.", p))
            .into_any_element();
    };
    let type_label = match spec.chart_type.as_str() {
        "line" => "Line chart",
        "area" => "Area chart",
        "donut" | "pie" => "Donut chart",
        _ => "Bar chart",
    };
    let max = spec
        .values
        .iter()
        .flat_map(|v| v.iter())
        .cloned()
        .fold(0.0f64, f64::max)
        .max(1e-9);
    let bars_h = 168.0f32;
    let groups = spec.labels.len();

    let mut chart = div().flex().flex_row().items_end().gap(px(6.)).w_full().h(px(236.));
    let series_count = spec.series.len().max(1);
    let bar_w = if series_count > 1 { 12.0 } else if groups > 10 { 14.0 } else { 22.0 };
    for gi in 0..groups {
        let mut group_bars = div()
            .flex()
            .flex_row()
            .items_end()
            .justify_center()
            .gap(px(3.))
            .h(px(bars_h));
        for si in 0..series_count {
            let val = spec.values.get(si).and_then(|v| v.get(gi)).copied().unwrap_or(0.0);
            let bar_h = ((val / max) as f32 * bars_h).max(3.0);
            group_bars = group_bars.child(
                div()
                    .flex_none()
                    .w(px(bar_w))
                    .h(px(bar_h))
                    .rounded_t(px(4.))
                    .bg(series_color(si, p))
                    .with_animation(
                        SharedString::from(format!("bar_{}_{}_{}", sid, gi, si)),
                        Animation::new(Duration::from_millis(420 + 25 * gi as u64)).with_easing(motion::ease_smooth),
                        move |d: Div, t| d.h(px(bar_h * t.max(0.05))),
                    ),
            );
        }
        let value_label = if series_count == 1 {
            let val = spec.values.first().and_then(|v| v.get(gi)).copied().unwrap_or(0.0);
            div()
                .mb(px(4.))
                .text_size(px(10.5))
                .font_family("Consolas")
                .text_color(p.ink_muted)
                .whitespace_nowrap()
                .child(compact_number(val))
                .into_any_element()
        } else {
            div().h(px(17.)).into_any_element()
        };
        let label = spec.labels.get(gi).cloned().unwrap_or_default();
        chart = chart.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .items_center()
                .justify_end()
                .child(value_label)
                .child(group_bars)
                .child(
                    div()
                        .w_full()
                        .h(px(32.))
                        .pt(px(8.))
                        .text_size(px(11.))
                        .text_color(p.ink_muted)
                        .text_center()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(label),
                ),
        );
    }

    let header_title = spec.title.clone().unwrap_or_else(|| artifact.title.clone());
    let mut card = div()
        .w_full()
        .rounded(px(12.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper)
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(header_title),
                )
                .child(
                    div()
                        .flex_none()
                        .rounded_full()
                        .bg(p.paper_sunken)
                        .border_1()
                        .border_color(p.line_soft)
                        .px(px(8.))
                        .py(px(2.))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink_muted)
                        .child(type_label),
                ),
        );
    if series_count > 1 {
        let mut legend = div().flex().flex_row().flex_wrap().items_center().gap(px(10.));
        for (si, name) in spec.series.iter().enumerate() {
            legend = legend.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(div().size(px(8.)).rounded_full().bg(series_color(si, p)))
                    .child(div().text_size(px(11.5)).text_color(p.ink_muted).child(name.clone())),
            );
        }
        card = card.child(legend);
    }
    card = card.child(
        div()
            .w_full()
            .mt(px(4.))
            .child(div().w_full().h(px(1.)).bg(p.line_soft))
            .child(chart),
    );
    div().w_full().px(px(14.)).py(px(14.)).child(card).into_any_element()
}

// ---------------------------------------------------------------------------
// Mermaid diagram preview (nodes + labeled flow rows)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct FlowEdge {
    from: String,
    to: String,
    label: Option<String>,
}

fn parse_node_token(token: &str) -> (String, String) {
    let t = token.trim().trim_end_matches(';').trim();
    let id_end = t
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '_' || *c == '-'))
        .map(|(i, _)| i)
        .unwrap_or(t.len());
    let id = t[..id_end].trim().to_string();
    let rest = t[id_end..].trim();
    let mut label = String::new();
    if !rest.is_empty() {
        let inner = rest
            .trim_start_matches(|c| matches!(c, '[' | '(' | '{' | '>' | '/'))
            .trim_end_matches(|c| matches!(c, ']' | ')' | '}' | '>' | '/'))
            .trim()
            .trim_matches('"')
            .trim();
        label = inner.to_string();
    }
    let id = if id.is_empty() { t.chars().take(3).collect() } else { id };
    if label.is_empty() { label = id.clone(); }
    (id, label)
}

fn parse_mermaid(content: &str) -> (Vec<(String, String)>, Vec<FlowEdge>) {
    let mut nodes: Vec<(String, String)> = Vec::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let arrow_list = ["-.->", "-->", "---", "==>", "->>", "-->>", "--x", "--o"];
    let register = |tok: &str, nodes: &mut Vec<(String, String)>| -> (String, String) {
        let (id, label) = parse_node_token(tok);
        if id.is_empty() {
            return (id, label);
        }
        if let Some(existing) = nodes.iter_mut().find(|(nid, _)| *nid == id) {
            if existing.1 == existing.0 && label != existing.0 {
                existing.1 = label.clone();
            }
        } else {
            nodes.push((id.clone(), label.clone()));
        }
        (id, label)
    };
    for raw in content.lines() {
        let mut line = raw.trim();
        if line.is_empty() || line.starts_with("%%") {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("graph ")
            || lower.starts_with("flowchart")
            || lower.starts_with("sequencediagram")
            || lower.starts_with("classdiagram")
            || lower.starts_with("statediagram")
            || lower.starts_with("erdiagram")
            || lower.starts_with("gantt")
            || lower.starts_with("journey")
            || lower.starts_with("pie")
            || lower.starts_with("mindmap")
            || lower.starts_with("timeline")
            || lower.starts_with("subgraph")
            || lower == "end"
            || lower.starts_with("direction ")
            || lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("style ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("click ")
        {
            continue;
        }
        // Sequence-diagram messages: A->>B: label
        if let Some((left, right)) = line.split_once(':') {
            if let Some((a, arrow, b)) = split_arrow(left, &arrow_list) {
                let _ = arrow;
                let (from, _) = register(a, &mut nodes);
                let (to, _) = register(b, &mut nodes);
                edges.push(FlowEdge { from, to, label: Some(right.trim().trim_matches('"').to_string()) });
                continue;
            }
        }
        // Chain: A --> B --> C
        let mut parts: Vec<(String, Option<String>)> = Vec::new();
        let mut rest = line;
        loop {
            if let Some((left, arrow, right)) = split_arrow(rest, &arrow_list) {
                let mut right_clean = right.trim();
                let mut edge_label: Option<String> = None;
                if right_clean.starts_with('|') {
                    if let Some(end) = right_clean[1..].find('|') {
                        edge_label = Some(right_clean[1..1 + end].trim().to_string());
                        right_clean = right_clean[2 + end..].trim();
                    }
                }
                let _ = arrow;
                parts.push((left.trim().to_string(), edge_label));
                rest = right_clean;
                if split_arrow(rest, &arrow_list).is_none() {
                    if !rest.trim().is_empty() {
                        parts.push((rest.trim().to_string(), None));
                    }
                    break;
                }
            } else {
                if !rest.trim().is_empty() {
                    parts.push((rest.trim().to_string(), None));
                }
                break;
            }
        }
        if parts.len() >= 2 {
            for pair in parts.windows(2) {
                let (from, _) = register(&pair[0].0, &mut nodes);
                let (to, _) = register(&pair[1].0, &mut nodes);
                edges.push(FlowEdge { from, to, label: pair[0].1.clone() });
            }
        } else if parts.len() == 1 {
            register(&parts[0].0, &mut nodes);
        }
        line = line.trim_end_matches(';');
        let _ = line;
    }
    (nodes, edges)
}

fn split_arrow<'a>(line: &'a str, arrows: &[&str]) -> Option<(&'a str, usize, &'a str)> {
    let mut best: Option<(usize, usize)> = None;
    for a in arrows {
        if let Some(pos) = line.find(a) {
            match best {
                Some((bp, _)) if bp <= pos => {}
                _ => best = Some((pos, a.len())),
            }
        }
    }
    let (pos, arrow_len) = best?;
    let left = &line[..pos];
    let right = &line[pos + arrow_len..];
    if left.trim().is_empty() || right.trim().is_empty() {
        return None;
    }
    Some((left, arrow_len, right))
}

fn render_mermaid_preview(artifact: &Artifact, _sid: &str, p: &Palette) -> AnyElement {
    let (nodes, edges) = parse_mermaid(&artifact.content);
    if nodes.is_empty() {
        return div()
            .w_full()
            .px(px(14.))
            .py(px(14.))
            .child(empty_preview_card("This diagram is too complex to sketch inline. Open Source to view it.", p))
            .into_any_element();
    }
    let label_for = |id: &str| -> String {
        nodes
            .iter()
            .find(|(nid, _)| nid == id)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let node_pill = |label: String, primary: bool, p: &Palette| -> AnyElement {
        let bg = if primary { p.chart_1.opacity(0.13) } else { p.paper_sunken };
        let border = if primary { p.chart_1.opacity(0.35) } else { p.line };
        div()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .px(px(10.))
            .py(px(7.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(label)
            .into_any_element()
    };

    let mut col = div().flex().flex_col().w_full().gap(px(6.));
    if edges.is_empty() {
        for (i, (nid, label)) in nodes.iter().enumerate().take(24) {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .child(
                        div()
                            .flex_none()
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(p.chart_1.opacity(0.13))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.chart_1)
                            .child(format!("{}", i + 1)),
                    )
                    .child(div().flex_1().min_w(px(0.)).text_size(px(12.5)).text_color(p.ink).child(label.clone())),
            );
            let _ = nid;
        }
    } else {
        for edge in edges.iter().take(40) {
            // The edge label sits inline on the arrow: — Yes →, so it reads as
            // part of the connection instead of floating between two rows.
            let mut arrow_row = div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(3.))
                .w(px(92.))
                .child(div().flex_none().w(px(14.)).h(px(1.)).bg(p.line_strong));
            if let Some(label) = &edge.label {
                arrow_row = arrow_row.child(
                    div()
                        .min_w(px(0.))
                        .max_w(px(56.))
                        .text_size(px(10.5))
                        .line_height(px(14.))
                        .text_color(p.ink_muted)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(label.clone()),
                );
            }
            arrow_row = arrow_row.child(widgets::icon(IconName::ChevronRight, p.ink_faint, 12.));
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .gap(px(2.))
                    .child(node_pill(label_for(&edge.from), edge.label.is_none(), p))
                    .child(arrow_row)
                    .child(node_pill(label_for(&edge.to), false, p)),
            );
        }
    }

    div()
        .w_full()
        .px(px(14.))
        .py(px(14.))
        .child(
            div()
                .w_full()
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper)
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child("Flow"),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.ink_faint)
                                .child(format!(
                                    "{} node{} · {} connection{}",
                                    nodes.len(),
                                    if nodes.len() == 1 { "" } else { "s" },
                                    edges.len(),
                                    if edges.len() == 1 { "" } else { "s" }
                                )),
                        ),
                )
                .child(div().w_full().h(px(1.)).bg(p.line_soft))
                .child(col),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Web / SVG preview (headless browser screenshot inside a browser frame)
// ---------------------------------------------------------------------------

fn render_web_preview(
    root: &Root,
    open: &OpenArtifact,
    panel_width: f32,
    p: &Palette,
    cx: &mut Context<Root>,
) -> AnyElement {
    let artifact = &open.artifact;
    let key = &open.key;
    let state = root.artifact_previews.get(key);
    let img_w = (panel_width - 30.0).max(160.0);
    let img_h = (img_w * PREVIEW_WINDOW_H as f32 / PREVIEW_WINDOW_W as f32).round().max(120.0);

    let frame = |body: AnyElement, p: &Palette| -> Div {
        div()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.line)
            .bg(p.paper)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .h(px(32.))
                    .px(px(12.))
                    .bg(p.paper_sunken)
                    .border_b_1()
                    .border_color(p.line_soft)
                    .child(div().flex().flex_row().items_center().gap(px(5.)).child(div().size(px(8.)).rounded_full().bg(p.line_strong)).child(div().size(px(8.)).rounded_full().bg(p.line_strong)).child(div().size(px(8.)).rounded_full().bg(p.line_strong)))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .justify_center()
                            .child(
                                div()
                                    .rounded_full()
                                    .bg(p.paper)
                                    .border_1()
                                    .border_color(p.line_soft)
                                    .px(px(10.))
                                    .py(px(2.))
                                    .text_size(px(10.))
                                    .font_family("Consolas")
                                    .text_color(p.ink_faint)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(format!("artifact://{}", artifact.filename)),
                            ),
                    )
                    .child(div().w(px(34.))),
            )
            .child(body)
    };

    let body: AnyElement = match state {
        Some(ArtifactPreview::Ready(path)) => {
            img(PathBuf::from(path))
                .w_full()
                .h(px(img_h))
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        }
        Some(ArtifactPreview::Failed(err)) => {
            let err = err.clone();
            let art = artifact.clone();
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .w_full()
                .h(px(img_h))
                .px(px(24.))
                .bg(p.paper_sunken)
                .child(widgets::icon(IconName::TriangleAlert, p.warning, 22.))
                .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(p.ink).child("Preview unavailable"))
                .child(div().text_size(px(11.5)).text_color(p.ink_muted).text_center().child(err))
                .child(
                    div()
                        .id("artifact_open_browser_retry")
                        .mt(px(4.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .h(px(32.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.paper)
                        .cursor_pointer()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .hover(move |s| s.bg(p.overlay_hover))
                        .active(move |s| s.opacity(0.8))
                        .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                            this.open_artifact_in_browser(&art, cx);
                        }))
                        .child(widgets::icon(IconName::ExternalLink, p.ink_muted, 14.))
                        .child("Open in browser"),
                )
                .into_any_element()
        }
        _ => {
            // Loading skeleton: pulsing page placeholder under the browser chrome.
            let bar = |w: f32, h: f32, color: Rgba| -> Div {
                div().w(px(w)).h(px(h)).rounded(px(4.)).bg(color)
            };
            let skeleton = div()
                .flex()
                .flex_col()
                .gap(px(9.))
                .w_full()
                .h(px(img_h))
                .p(px(22.))
                .bg(p.paper_sunken)
                .child(bar(52.0, 8.0, p.overlay_selected))
                .child(bar(170.0, 16.0, p.overlay_selected))
                .child(div().h(px(4.)))
                .child(bar(240.0, 8.0, p.overlay_hover))
                .child(bar(205.0, 8.0, p.overlay_hover))
                .child(bar(228.0, 8.0, p.overlay_hover))
                .child(div().h(px(4.)))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.))
                        .child(div().flex_1().h(px(54.)).rounded(px(8.)).bg(p.overlay_hover))
                        .child(div().flex_1().h(px(54.)).rounded(px(8.)).bg(p.overlay_hover))
                        .child(div().flex_1().h(px(54.)).rounded(px(8.)).bg(p.overlay_hover)),
                )
                .with_animation(
                    SharedString::from(format!("art_web_loading_{}", safe_id(key))),
                    Animation::new(Duration::from_millis(1300)).repeat_synced().with_easing(|t| t),
                    |d: Div, t| d.opacity(0.55 + 0.40 * (t * std::f32::consts::PI).sin()),
                );
            div()
                .relative()
                .w_full()
                .child(skeleton)
                .child(
                    div()
                        .absolute()
                        .bottom(px(12.))
                        .left(px(0.))
                        .right(px(0.))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .rounded_full()
                                .bg(p.paper)
                                .border_1()
                                .border_color(p.line)
                                .px(px(10.))
                                .py(px(4.))
                                .text_size(px(11.))
                                .text_color(p.ink_muted)
                                .child(widgets::icon(IconName::LoaderCircle, p.ink_muted, 12.))
                                .child("Rendering preview…"),
                        ),
                )
                .into_any_element()
        }
    };

    let mut col = div().flex().flex_col().gap(px(8.)).w_full().px(px(14.)).py(px(14.)).child(frame(body, p));
    col = col.child(
        div()
            .text_size(px(11.5))
            .line_height(px(16.))
            .text_color(p.ink_faint)
            .child("Rendered in an isolated headless view. Open in browser to interact with the page."),
    );
    col.into_any_element()
}

// ---------------------------------------------------------------------------
// Preview generation (headless Edge/Chrome), export, open in browser
// ---------------------------------------------------------------------------

fn rgba_bytes(c: Rgba) -> (u8, u8, u8) {
    (
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Writes (once per content hash) the live-rendered HTML for the embedded
/// WebView2 and returns its `file:///` URL. Kept separate from the headless
/// preview files so both can coexist.
fn live_webview_url(artifact: &Artifact, cache_dir: &Path) -> Option<String> {
    let id = stable_hash(&format!("live:{}:{}:{}", artifact.title, artifact.filename, artifact.content));
    // `page_`, not the older `live_`: those files were saved without PAGE_RULES.
    let path = cache_dir.join(format!("page_{id:016x}.html"));
    if !path.exists() {
        std::fs::create_dir_all(cache_dir).ok()?;
        std::fs::write(&path, html_document(artifact)).ok()?;
    }
    Some(file_url(&path))
}

fn stable_hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn file_url(path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    let p = p.replace('%', "%25").replace(' ', "%20").replace('#', "%23");
    format!("file:///{p}")
}

/// Theme contract injected before every artifact page's own styles. The
/// `--zwork-*` custom properties mirror zWork's Parchment palette and switch
/// with `light-dark()` / the WebView's preferred color scheme. Pages can use
/// these variables directly or override them with their own `light-dark()`
/// / `@media (prefers-color-scheme: dark)` rules.
pub(crate) const ARTIFACT_THEME_CSS: &str = r#"
:root{
  color-scheme: light dark;
  --zwork-bg: light-dark(#f2f0e8, #161618);
  --zwork-surface: light-dark(#eae8e0, #1f1f22);
  --zwork-surface-2: light-dark(#e4e1d7, #242428);
  --zwork-ink: light-dark(#302e28, #ececea);
  --zwork-ink-soft: light-dark(#504c44, #d5d5d3);
  --zwork-ink-muted: light-dark(#6a665d, #a0a09d);
  --zwork-ink-faint: light-dark(#9b968a, #6c6c6a);
  --zwork-line: light-dark(#dad6ca, #2d2d31);
  --zwork-line-soft: light-dark(#e4e0d4, #28282c);
  --zwork-line-strong: light-dark(#c8c4b8, #3e3e42);
  --zwork-accent: light-dark(#302e28, #ececea);
}
html{background-color:var(--zwork-bg);}
body{margin:0;background-color:var(--zwork-bg);color:var(--zwork-ink);}
/* Artifacts scroll with the wheel/touch but never show a browser scrollbar. */
*{scrollbar-width:none !important;-ms-overflow-style:none !important;}
*::-webkit-scrollbar{display:none !important;width:0 !important;height:0 !important;}
"#;

fn theme_prelude() -> String {
    format!(
        "<meta name=\"color-scheme\" content=\"light dark\"><style id=\"zwork-theme-base\">{ARTIFACT_THEME_CSS}</style><script>(function(){{try{{var d=window.matchMedia&&window.matchMedia('(prefers-color-scheme: dark)').matches;document.documentElement.setAttribute('data-zwork-theme',d?'dark':'light');}}catch(e){{}}}})();</script>"
    )
}

/// Inserts the theme prelude at the very start of the page head (so page styles
/// still win over the base rules) or introduces a head if the page has none.
fn inject_theme_prelude(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let prelude = theme_prelude();
    if let Some(pos) = lower.find("<head") {
        if let Some(gt) = html[pos..].find('>') {
            let idx = pos + gt + 1;
            return format!("{}{}{}", &html[..idx], prelude, &html[idx..]);
        }
    }
    if let Some(pos) = lower.find("<html") {
        if let Some(gt) = html[pos..].find('>') {
            let idx = pos + gt + 1;
            return format!("{}<head>{}</head>{}", &html[..idx], prelude, &html[idx..]);
        }
    }
    format!("<!doctype html><html><head><meta charset=\"utf-8\">{prelude}</head><body>{html}</body></html>")
}

/// Rules every preview page starts with. A page is written by a model that may
/// have been steered by something it read, and it runs without a click (as in
/// the current app), so it gets its own scripts and styles and nothing else:
/// no internet, no local server, no frames, no forms. Leaving the page is
/// blocked in `webview.rs`, which a rule in the page can't do.
const PAGE_RULES: &str = "<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'; webrtc 'block'\"><meta http-equiv=\"x-dns-prefetch-control\" content=\"off\"><meta name=\"referrer\" content=\"no-referrer\">";

/// The page to show. The rules come before anything the page itself says: a
/// place inside it (its `<head>`) can be faked with a comment.
fn html_document(artifact: &Artifact) -> String {
    format!("{PAGE_RULES}{}", page_html(artifact))
}

fn page_html(artifact: &Artifact) -> String {
    match artifact.kind {
        ArtifactKind::Svg => {
            let content = &artifact.content;
            let has_xml = content.trim_start().starts_with("<?xml");
            let svg = if has_xml {
                // An XML prolog inside an HTML document would switch the parser
                // into XML quirks; strip just the declaration.
                match content.find("?>") {
                    Some(i) => &content[i + 2..],
                    None => content.as_str(),
                }
            } else {
                content.as_str()
            };
            let prelude = theme_prelude();
            format!(
                "<!doctype html><html><head><meta charset=\"utf-8\">{prelude}<style>html,body{{margin:0;height:100%;}}body{{display:flex;align-items:center;justify-content:center;background:var(--zwork-bg);color:var(--zwork-ink);padding:28px;box-sizing:border-box;}}svg{{max-width:100%;max-height:100%;height:auto;width:auto;filter:drop-shadow(0 10px 22px rgba(20,16,10,.18));border-radius:10px;}}</style></head><body>{svg}</body></html>",
            )
        }
        ArtifactKind::Web => {
            let content = &artifact.content;
            let lower = content.to_ascii_lowercase();
            if lower.contains("<html") || lower.contains("<!doctype") {
                inject_theme_prelude(content)
            } else {
                let prelude = theme_prelude();
                format!(
                    "<!doctype html><html><head><meta charset=\"utf-8\">{prelude}<style>html,body{{margin:0;min-height:100%;}}body{{font-family:Inter,system-ui,-apple-system,'Segoe UI',sans-serif;background:var(--zwork-bg);color:var(--zwork-ink);padding:32px;box-sizing:border-box;line-height:1.55;}}button,input,select,textarea{{font:inherit;}}img,svg{{max-width:100%;}}</style></head><body>{content}</body></html>"
                )
            }
        }
        _ => artifact.content.clone(),
    }
}

fn browser_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(explicit) = std::env::var("ZWORK_BROWSER_BIN") {
        if !explicit.trim().is_empty() {
            out.push(PathBuf::from(explicit));
        }
    }
    #[cfg(target_os = "windows")]
    {
        let rels = [
            r"Microsoft\Edge\Application\msedge.exe",
            r"Google\Chrome\Application\chrome.exe",
            r"Chromium\Application\chrome.exe",
        ];
        for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                for rel in rels {
                    out.push(PathBuf::from(&base).join(rel));
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ] {
            out.push(PathBuf::from(p));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for name in ["google-chrome", "chromium", "chromium-browser", "microsoft-edge"] {
            if let Ok(path) = std::env::var("PATH") {
                for dir in std::env::split_paths(&path) {
                    out.push(dir.join(name));
                }
            }
        }
    }
    out
}

async fn render_preview_png(artifact: &Artifact, cache_dir: &Path, seq: u64, dark: bool) -> Result<PathBuf, String> {
    let browser = browser_candidates()
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "No Chromium-based browser found for previews.".to_string())?;
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("couldn't create preview cache: {e}"))?;
    let id = stable_hash(&format!("{}:{}:{}", artifact.title, artifact.filename, artifact.content));
    // Theme is part of the filename so light/dark screenshots never overwrite
    // each other, and `--blink-settings=preferredColorScheme` pins the page's
    // `prefers-color-scheme` / `light-dark()` to zWork's active theme.
    let stem = format!("{id:016x}_{seq}_{}", if dark { "d" } else { "l" });
    let html_path = cache_dir.join(format!("preview_{stem}.html"));
    let png_path = cache_dir.join(format!("preview_{stem}.png"));
    let profile_dir = cache_dir.join(format!("profile_{stem}"));
    std::fs::write(&html_path, html_document(artifact)).map_err(|e| format!("couldn't write preview page: {e}"))?;
    let _ = std::fs::remove_file(&png_path);

    let mut cmd = tokio::process::Command::new(&browser);
    cmd.arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--hide-scrollbars")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-extensions")
        .arg("--disable-background-networking")
        .arg("--disable-sync")
        .arg("--mute-audio")
        // The page may not reach any server while its picture is taken, by a link or a redirect either.
        .arg("--host-resolver-rules=MAP * ~NOTFOUND")
        .arg("--proxy-server=direct://")
        .arg(if dark {
            "--blink-settings=preferredColorScheme=0"
        } else {
            "--blink-settings=preferredColorScheme=1"
        })
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg(format!("--window-size={PREVIEW_WINDOW_W},{PREVIEW_WINDOW_H}"))
        .arg(format!("--screenshot={}", png_path.display()))
        .arg(file_url(&html_path))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let status = match tokio::time::timeout(Duration::from_secs(25), cmd.status()).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            let _ = std::fs::remove_dir_all(&profile_dir);
            return Err(format!("couldn't launch the preview renderer: {e}"));
        }
        Err(_) => {
            let _ = std::fs::remove_dir_all(&profile_dir);
            return Err("The preview renderer took too long.".into());
        }
    };
    let _ = std::fs::remove_dir_all(&profile_dir);
    if !status.success() {
        return Err("The preview renderer couldn't draw this page.".into());
    }
    let ok = std::fs::metadata(&png_path).map(|m| m.len() > 0).unwrap_or(false);
    if !ok {
        return Err("The preview renderer didn't finish the screenshot.".into());
    }
    Ok(png_path)
}

pub(crate) fn sanitize_file_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('-');
        } else {
            out.push(c);
        }
    }
    let out = out.trim().trim_matches('.').trim().to_string();
    if out.is_empty() { "artifact.txt".into() } else { out }
}

fn unique_export_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match filename.rfind('.') {
        Some(i) if i > 0 => (&filename[..i], &filename[i..]),
        _ => (filename, ""),
    };
    for n in 2..10_000 {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem} (copy){ext}"))
}

/// Saves into Downloads under a name that isn't taken yet.
pub(crate) fn save_to_downloads(name: &str, content: &[u8]) -> Result<PathBuf, String> {
    let dir = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .ok_or_else(|| "Couldn't find your Downloads folder.".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't open Downloads: {e}"))?;
    let path = unique_export_path(&dir, name);
    std::fs::write(&path, content).map_err(|e| format!("couldn't write the file: {e}"))?;
    Ok(path)
}

fn export_artifact(artifact: &Artifact) -> Result<PathBuf, String> {
    let mut content = artifact.content.clone();
    if matches!(artifact.kind, ArtifactKind::Document | ArtifactKind::Code | ArtifactKind::React) && !content.ends_with('\n') {
        content.push('\n');
    }
    save_to_downloads(&sanitize_file_name(&artifact.filename), content.as_bytes())
}

fn open_artifact_file(artifact: &Artifact, cache_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(cache_dir).map_err(|e| format!("couldn't create the preview folder: {e}"))?;
    let id = stable_hash(&format!("open:{}:{}:{}", artifact.title, artifact.filename, artifact.content));
    let path = cache_dir.join(format!("open_{id:016x}.html"));
    std::fs::write(&path, html_document(artifact)).map_err(|e| format!("couldn't write the preview page: {e}"))?;
    open_path(&path)
}

#[cfg(test)]
mod page_rules_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_page_starts_with_the_rules() {
        for kind in [ArtifactKind::Web, ArtifactKind::Svg, ArtifactKind::Code] {
            for content in ["<!-- <head> --><script>1</script><html><head></head></html>", "<p>hi", "<?xml ?><svg/>", "<!doctype html><body>x", ""] {
                let page = html_document(&Artifact {
                    title: String::new(),
                    kind,
                    language: String::new(),
                    content: content.into(),
                    filename: String::new(),
                });
                assert!(page.starts_with(PAGE_RULES), "{page}");
            }
        }
        assert!(PAGE_RULES.contains("default-src 'none'") && PAGE_RULES.contains("connect-src 'none'"));
        assert!(!PAGE_RULES.contains("http://") && !PAGE_RULES.contains("https:"));
    }
}

#[cfg(all(test, target_os = "windows"))]
mod building_snapshot_tests {
    use super::{building_snapshot_cut, partial_snapshot_is_renderable};
    use crate::artifacts::ArtifactKind;

    const PAGE: &str = "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Hours worked per day</title>\n<style>\n  html, body { margin: 0; background: #161618; }\n  body { font-family: system-ui, -apple-system, \"Segoe UI\", Roboto, sans-serif; color: #ececea; font-size: 13px; }\n  .wrap { max-width: 720px; margin: 0 auto; padding: 22px 20px 26px; }\n  h1 { font-size: 22px; font-weight: 650; letter-spacing: -0.015em; margin: 0 0 4px; }\n  .controls { display: flex; flex-wrap: wrap; gap: 8px 18px; align-items: center; margin-bottom: 18px; }\n  .chip { border: 1px solid #2d2d31; background: #1f1f22; color: #d5d5d3; padding: 5px 11px; border-radius: 999px; }\n  .rows { display: flex; flex-direction: column; gap: 10px; }\n  .row { display: grid; grid-template-columns: 128px 1fr 84px; align-items: center; gap: 12px; }\n  .track { height: 24px; border-radius: 7px; background: #242428; overflow: hidden; }\n  .bar { height: 100%; border-radius: 7px; transition: width .7s cubic-bezier(.2,.7,.2,1); }\n</style>\n</head>\n<body>\n<div class=\"wrap\">\n  <h1>Hours worked per day</h1>\n  <p class=\"sub\">Sample data for illustration.</p>\n</div>\n<script>\n  const data = [8, 7.5, 9];\n</script>\n</body>\n</html>\n";

    #[test]
    fn mid_style_and_head_prefixes_are_not_renderable() {
        let k = ArtifactKind::Web;
        // Still inside <head>/<style>: an unclosed <style> swallows the rest.
        assert!(!partial_snapshot_is_renderable("<!DOCTYPE html>\n<html><head><style>\n  body {", k));
        assert!(!partial_snapshot_is_renderable("<html><head><style>body{color:red}", k));
        // Style closed but the <body> tag hasn't arrived yet.
        assert!(!partial_snapshot_is_renderable("<html><head><style>body{}</style></head>\n", k));
        // <body> opened but nothing inside yet.
        assert!(!partial_snapshot_is_renderable("<html><head></head><body>\n  ", k));
        assert!(!partial_snapshot_is_renderable("<html><body></body></html>", k));
    }

    #[test]
    fn body_content_is_renderable_and_open_scripts_still_gate() {
        let k = ArtifactKind::Web;
        let with_body = "<!DOCTYPE html>\n<html><head><style>body{}</style></head><body><div class=\"wrap\"><h1>Hi</h1></div></body></html>";
        assert!(partial_snapshot_is_renderable(with_body, k));
        // Body content present, but a <script> is mid-stream.
        assert!(!partial_snapshot_is_renderable(
            "<html><head><style>body{}</style></head><body><div id=\"app\"></div><script>const x = 1;",
            k
        ));
        assert!(partial_snapshot_is_renderable(
            "<html><head><style>body{}</style></head><body><div id=\"app\"></div><script>const x = 1;</script></body></html>",
            k
        ));
        // Fragment pages (wrapped in a body by html_document) render as they stream.
        assert!(partial_snapshot_is_renderable("<section><h1>Plans</h1><p>Simple pricing</p></section>", k));
        assert!(!partial_snapshot_is_renderable("<section><style>.x{", k));
    }

    #[test]
    fn svg_prefixes_need_svg_and_closed_style() {
        assert!(!partial_snapshot_is_renderable("<div>not svg yet</div>", ArtifactKind::Svg));
        assert!(partial_snapshot_is_renderable("<svg viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"4\"/>", ArtifactKind::Svg));
        assert!(!partial_snapshot_is_renderable("<svg><style>.a{fill:red}", ArtifactKind::Svg));
    }

    #[test]
    fn snapshot_cut_prefers_line_boundaries() {
        let content = "line one is here\nline two is here\nline three is here\n";
        let cut = building_snapshot_cut(content, 20);
        assert_eq!(&content[..cut], "line one is here\n");
        assert!(content.is_char_boundary(cut));
        // A giant single line falls back to the raw character cut.
        let long = "x".repeat(500);
        assert_eq!(building_snapshot_cut(&long, 400), 400);
    }

    #[test]
    fn progressive_prefixes_of_a_real_page_only_become_renderable_with_body() {
        let k = ArtifactKind::Web;
        let total = PAGE.chars().count();
        let mut seen_mid_style = false;
        let mut first_renderable: Option<usize> = None;
        let mut n = 400usize;
        loop {
            let cut = if n >= total { total } else { building_snapshot_cut(PAGE, n) };
            let snap = &PAGE[..cut];
            if !seen_mid_style && n < total && !partial_snapshot_is_renderable(snap, k) {
                assert!(
                    !snap.contains("<h1>"),
                    "early snapshots are still inside the head/style: {snap}"
                );
                seen_mid_style = true;
            }
            if partial_snapshot_is_renderable(snap, k) {
                first_renderable = Some(n);
                break;
            }
            if n >= total {
                break;
            }
            n += 400;
        }
        assert!(seen_mid_style, "test page should have mid-style prefixes");
        let first = first_renderable.expect("page becomes renderable");
        let cut = if first >= total { total } else { building_snapshot_cut(PAGE, first) };
        let snap = &PAGE[..cut];
        assert!(snap.contains("</style>"), "style must be closed: {snap}");
        assert!(snap.contains("<h1>Hours worked"), "body content must be present: {snap}");
    }
}
