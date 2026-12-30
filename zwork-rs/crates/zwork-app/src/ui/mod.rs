//! GPUI views for the native zWork app.

pub mod artifact;
pub mod auth;
pub mod avatar_crop;
pub mod boot;
pub mod chat;
pub mod chat_export;
pub mod markdown_view;
pub mod motes;
pub mod motion;
pub(crate) mod page;
pub mod palette;
pub mod selectable_text;
pub mod settings;
pub mod crew_face;
pub mod diagram;
pub mod sidebar;
pub mod thinking_logo;
pub mod ui_blocks_view;
pub mod usage;
pub mod views;
pub mod voice_aura;
pub mod webview;
pub mod widgets;
pub mod pilot;
mod report;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{
    ActionAllChats, ActionFocusComposer, ActionNewChat, ActionOpenSettings, ActionQuit, ActionSearch, ActionShortcuts,
    ActionToggleSidebar, Root, Screen, View,
};
use crate::ui::chat::with_alpha;

const SIDEBAR_W: f32 = 248.0;

/// macOS draws its own window buttons over the top-left corner (App.tsx
/// `hasTrafficLights`), so there we draw none and leave room for them.
pub(crate) const TRAFFIC_LIGHTS: bool = cfg!(target_os = "macos");

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Advance the inline-WebView frame counter so previews that scrolled
        // away (or belong to another chat) are torn down.
        self.artifact_webviews.begin_frame();
        // A desktop notification was clicked: bring zWork forward and open the
        // chat (or the Motes page) whose reply finished.
        if let Some((chat_id, is_mote)) = self.pending_notification_open.take() {
            window.activate_window();
            if is_mote {
                self.open_view(View::Motes, window, cx);
            } else {
                self.open_chat(&chat_id, window, cx);
            }
        }
        let main = self.screen == crate::app::Screen::Main && self.view == View::Chat;
        if main && std::mem::take(&mut self.pending_composer_focus) {
            self.focus_composer(window, cx);
        }
        if let Some(asked) = self.home_ask_arrived.take() {
            self.home_ask_input.update(cx, |i, cx| {
                if i.value().trim() == asked {
                    i.set_value("", window, cx);
                }
            });
        }
        // The chat just started or got its real id: the text in the box belongs to it now.
        if main {
            self.draft_for = self.draft_key();
        }
        // Picture chosen in the background avatar picker: open the crop editor.
        if let Some(path) = self.pending_avatar_pick.take() {
            self.begin_avatar_crop(path, window, cx);
        }
        // Deferred composer text (dictation partial/final gets applied with a Window).
        if let Some(text) = self.pending_composer_set.take() {
            // Writing goes on after the text. Placing the cursor also focuses the box,
            // so not while a page without it is open.
            let end = gpui_kit::base::input::Position::new(text.matches('\n').count() as u32, u32::MAX);
            let place = self.view == View::Chat;
            self.composer.update(cx, |state, cx| {
                state.set_value(text, window, cx);
                if place {
                    state.set_cursor_position(end, window, cx);
                }
            });
            self.placeholder_synced.clear();
        }
        if let Some(text) = self.pending_mote_set.take() {
            let end = gpui_kit::base::input::Position::new(text.matches('\n').count() as u32, u32::MAX);
            let place = self.view == View::Motes;
            self.mote_message_input.update(cx, |state, cx| {
                state.set_value(text, window, cx);
                if place {
                    state.set_cursor_position(end, window, cx);
                }
            });
        }
        if let Some(text) = self.project_instr_pending.take() {
            self.project_instr_input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        // Deferred note text import (set_value needs a window).
        if let Some((title, content)) = self.note_pending.take() {
            self.note_title_input.update(cx, |state, cx| state.set_value(title, window, cx));
            // Only while Notes shows: the note may arrive after they've moved on.
            let empty = content.trim().is_empty() && self.view == View::Notes;
            self.note_editor.update(cx, |state, cx| {
                state.set_value(content, window, cx);
                // An empty note is ready to type into, as on the web.
                if empty {
                    state.focus(window, cx);
                }
            });
        }
        // Deferred mote form sync (name + focus loaded from the sidecar).
        if let Some((name, focus)) = self.mote_form_pending.take() {
            self.mote_name_input.update(cx, |state, cx| state.set_value(name, window, cx));
            self.mote_focus_input.update(cx, |state, cx| state.set_value(focus, window, cx));
        }
        // Deferred party editor form (name + picked members).
        if let Some((name, selected)) = self.party_form_pending.take() {
            self.party_name_input.update(cx, |state, cx| state.set_value(name, window, cx));
            self.party_members_selected = selected;
        }
        // A Mote steer that missed its run hands the text back to the composer.
        if let Some(text) = self.mote_resend_text.take() {
            let cur = self.mote_message_input.read(cx).value().to_string();
            let next = if cur.trim().is_empty() { text } else { format!("{text}\n{cur}") };
            self.mote_message_input.update(cx, |state, cx| state.set_value(next, window, cx));
        }
        if let Some(settings) = self.profile_pending.take() {
            let profile = settings.get("profile").cloned().unwrap_or(serde_json::Value::Null);
            let val = |k: &str| profile.get(k).and_then(serde_json::Value::as_str).unwrap_or("").to_string();
            let (name, work, about, style) = (val("name"), val("work"), val("about"), val("reply_style"));
            self.profile_name_input.update(cx, |state, cx| state.set_value(name, window, cx));
            self.profile_work_input.update(cx, |state, cx| state.set_value(work, window, cx));
            self.profile_about_input.update(cx, |state, cx| state.set_value(about, window, cx));
            self.profile_style_input.update(cx, |state, cx| state.set_value(style, window, cx));
        }
        // Keep the composer placeholder in step with landing vs. conversation.
        let want_ph = self.composer_placeholder();
        if self.placeholder_synced != want_ph {
            self.placeholder_synced = want_ph.clone();
            self.composer.update(cx, |state, cx| state.set_placeholder(want_ph, window, cx));
        }

        let p = self.palette;
        let screen = self.screen;

        // Keep auto-follow in step when the scrollbar thumb is dragged (that path
        // changes the offset without a wheel ScrollEvent).
        if screen == Screen::Main && self.view == View::Chat {
            let off_y = f32::from(self.scroll.offset().y);
            if (off_y - self.last_scroll_y).abs() > 0.5 {
                self.last_scroll_y = off_y;
                let max_y = f32::from(self.scroll.max_offset().y).max(0.0);
                if max_y > 0.0 {
                    self.stream_follow = off_y <= -(max_y - 8.0);
                }
            }
        }
        let file_drop_active = screen == Screen::Main && self.view == View::Chat;

        // Login is a fixed-size window: no resizing past its opening bounds.
        crate::window_lock::sync_login_lock(window, screen == Screen::Login);
        if screen != Screen::Boot && !std::mem::replace(&mut self.start_logged, true) {
            // On the next frame, so this one has really been drawn.
            let backend = self.backend.clone();
            window.on_next_frame(move |_, _| crate::backend::log_start(&backend, &format!("{screen:?} shown")));
        }
        let chat_menu = sidebar::chat_menu_entity(window, cx);
        div()
            .size_full()
            .relative()
            .bg(p.paper_sidebar)
            .text_color(p.ink)
            .text_size(px(13.))
            .font_family("Inter")
            .key_context("zwork")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ActionNewChat, window, cx| {
                // Inside a project's sidebar, a new chat starts in that project, as in React.
                match this.sidebar_project.clone() {
                    Some(id) => this.open_project(&id, window, cx),
                    None => this.new_chat(cx),
                }
                this.focus_composer(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ActionToggleSidebar, window, cx| {
                this.toggle_sidebar(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ActionFocusComposer, window, cx| {
                this.focus_composer(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ActionOpenSettings, window, cx| {
                this.open_view(View::Settings, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ActionSearch, window, cx| {
                this.open_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ActionAllChats, _w, cx| {
                this.sidebar_project = None;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ActionShortcuts, _w, cx| {
                this.shortcuts_open = !this.shortcuts_open && this.screen == Screen::Main;
                cx.notify();
            }))
            // Text fields and the quick search see Escape first and stop it when they use it.
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                if this.crew_stage_key(&ev.keystroke.key, window, cx) {
                    return;
                }
                if ev.keystroke.key != "escape" {
                    return;
                }
                if chat_menu.read(cx).is_some() {
                    chat_menu.update(cx, |menu, _| *menu = None);
                    return cx.notify();
                }
                this.close_on_escape(window, cx);
            }))
            .on_action(cx.listener(|_this, _: &ActionQuit, _w, cx| {
                cx.quit();
            }))
            .when(file_drop_active, |d| {
                d.can_drop(|dragged, _, _| dragged.is::<ExternalPaths>())
                    .on_drag_move::<ExternalPaths>(cx.listener(
                        |this, _ev: &DragMoveEvent<ExternalPaths>, _w, cx| {
                            if !this.file_drag_over {
                                this.file_drag_over = true;
                                cx.notify();
                            }
                        },
                    ))
                    .on_file_drop_exit(cx.listener(|this, _ev: &FileDropEvent, _w, cx| {
                        if this.file_drag_over {
                            this.file_drag_over = false;
                            cx.notify();
                        }
                    }))
                    .on_drop::<ExternalPaths>(cx.listener(
                        |this, paths: &ExternalPaths, _w, cx| {
                            this.file_drag_over = false;
                            this.attach_paths(paths.paths().to_vec(), cx);
                            cx.notify();
                        },
                    ))
            })
            .child(match screen {
                Screen::Boot => self.render_boot(window, cx),
                Screen::Login => self.render_login(window, cx),
                Screen::Onboarding => self.render_onboarding(window, cx),
                Screen::Main => self.render_main(window, cx),
            })
            .when(screen != Screen::Main && screen != Screen::Login, |d| d.child(self.caption_buttons(window, cx)))
            .when(file_drop_active && self.file_drag_over, |d| d.child(self.render_file_drop_overlay()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| this.dismiss_composer_menus(cx)),
            )
    }
}

impl Root {
    /// Full-window drop layer shown while OS files are dragged over the app.
    fn render_file_drop_overlay(&self) -> AnyElement {
        let p = self.palette;
        let card = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .px(px(44.))
            .py(px(32.))
            .rounded(px(18.))
            .border_2()
            .border_dashed()
            .border_color(with_alpha(p.ink, 0.24))
            .bg(p.paper)
            .shadow(vec![BoxShadow::new(px(0.), px(18.), with_alpha(p.ink, 0.16))
                .blur_radius(px(44.))
                .spread_radius(px(-8.))])
            .child(widgets::icon(IconName::Upload, p.ink_muted, 34.))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child("Drop files to attach"),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(p.ink_muted)
                    .child("PDFs, spreadsheets, photos and more"),
            );
        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .bg(with_alpha(p.ink, 0.10))
            .child(card.with_animation(
                "file_drop_overlay_in",
                Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth),
                |d: Div, t| d.relative().top(px(2.0 * (1.0 - t))),
            ))
            // The whole layer fades, its tint included (React's `animate-fade-in` on it).
            .with_animation("file_drop_overlay_fade", Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |d, t| d.opacity(t))
            .into_any_element()
    }

    /// Toggle the sidebar and persist the preference. The width / pane / controls
    /// transitions pick the new target up on the next render.
    fn toggle_sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // Settings puts its own list there, so there is nothing to hide.
        if self.view == View::Settings {
            return;
        }
        self.sidebar_open = !self.sidebar_open;
        self.account_menu_open = false;
        self.prefs.sidebar_open = self.sidebar_open;
        self.prefs.save(&self.prefs_path);
        cx.notify();
    }

    /// Invisible hit surface that lets the user drag the window by grabbing its
    /// background (custom transparent titlebar — the Windows backend hides the
    /// native title bar, so there is no OS-provided grab area).
    ///
    /// Callers MUST declare this as the FIRST (bottom-most) absolute child of
    /// their container and make sure every interactive control painted above it
    /// is `.occlude()`d. GPUI's mouse hit test collects every hitbox under the
    /// pointer until a `BlockMouse` (`.occlude()`) hitbox, so:
    ///   * over an occluding control the drag hitbox is not in the path — the
    ///     control keeps its clicks/hover and the OS sees a normal client area;
    ///   * over empty background the drag hitbox is the one that receives the
    ///     press.
    ///
    /// Two mechanisms cover the platforms:
    ///   * `WindowControlArea::Drag` registers the hitbox with GPUI's Windows
    ///     caption hit test (`WM_NCHITTEST` → `HTCAPTION`), which is what makes
    ///     the window movable on Windows (native move loop + Aero Snap +
    ///     double-click maximize). `start_window_move()` is a no-op on the
    ///     Windows backend, so this registration is required there.
    ///   * `on_mouse_down` → `window.start_window_move()` covers Linux, where
    ///     the compositor takes over the move. It only runs while the drag
    ///     hitbox is actually hovered (never beneath an occluding control).
    fn chrome_drag_surface(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(id)
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev: &MouseDownEvent, window, cx| {
                    #[cfg(not(target_os = "windows"))]
                    {
                        window.start_window_move();
                        // Don't let a second drag surface underneath start a
                        // second move for the same press.
                        cx.stop_propagation();
                    }
                    #[cfg(target_os = "windows")]
                    let _ = (window, cx);
                }),
            )
            .into_any_element()
    }

    /// 38px draggable band at the top of non-chat pages (App.tsx drag region).
    /// It has no interactive content over it, so it can also carry the native
    /// Windows drag area: the top strip of Today / Inbox / Notes / Scheduled /
    /// Projects / Settings is grabbable like a title bar.
    fn drag_band(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("pane_drag_band")
            .flex()
            .flex_none()
            .w_full()
            .h(px(38.))
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev: &MouseDownEvent, window, cx| {
                    window.start_window_move();
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    /// Window-level icon button (search / sidebar toggle): 28×28, 6px radius
    /// (`rounded-md`), 14px glyph, animated hover bg (house 140ms) and press
    /// dip, matching IconButton `sm` ghost.
    fn window_icon_button(
        &self,
        id: &'static str,
        icon: IconName,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    ) -> AnyElement {
        let p = self.palette;
        let feel = motion::Feel::new(motion::key("shell.win", id), window, cx);
        let fx = feel.sample(window, cx);
        let rest = motion::clear(p.overlay_hover);
        let bg = motion::mix(motion::mix(rest, p.overlay_hover, fx.hover), p.overlay_selected, fx.press);
        let fg: Rgba = motion::mix_rgb(p.ink_muted, p.ink, fx.hover);
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(6.))
            .bg(bg)
            .opacity(fx.press_opacity())
            .cursor_pointer()
            // Covers the window drag surface + pane drag band below (the
            // toggle sits over the pane's 38px drag band when the sidebar is
            // collapsed), so its clicks always win over window dragging.
            .occlude()
            .on_hover(feel.on_hover())
            .on_mouse_down(MouseButton::Left, feel.on_down())
            .on_mouse_up(MouseButton::Left, feel.on_up())
            .on_mouse_up_out(MouseButton::Left, feel.on_up())
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| on_click(this, window, cx)))
            .child(widgets::icon(icon, fg, 14.))
            .into_any_element()
    }

    fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // First: it also settles the palette for text over a wallpaper.
        let wallpaper = self.wallpaper_layer(window, cx);
        let p = self.palette;
        let offline = self.offline;
        let in_settings = self.view == View::Settings;
        let sidebar_open = self.sidebar_open || in_settings;
        let is_active_chat = self.view == View::Chat && self.active_chat_id.is_some();

        // One 200ms house-smooth curve drives the sidebar width, the pane's left
        // inset (253px ↔ 5px) and the window-level controls (182px ↔ 12px), so
        // the 5px seam stays constant through collapse/expand.
        let t = motion::sidebar_t(sidebar_open, window, cx);
        let sidebar_w = SIDEBAR_W * t;
        // Floating pane in windowed mode; flush, square corners when the window
        // is maximized or fullscreen so the app fills the screen edge to edge.
        let maximized = window.is_maximized() || window.is_fullscreen() || window.is_simple_fullscreen();
        let seam = if maximized { 0.0 } else { 5.0 };
        let pane_left = seam + SIDEBAR_W * t;
        // macOS: just right of its window buttons and centered on them, sidebar open or not.
        let (controls_left, controls_top) = if TRAFFIC_LIGHTS { (80.0, 18.0) } else { (12.0 + 170.0 * t, 14.0) };
        // In Settings the search button is alone there, so it takes the last place.
        let controls_left = if in_settings { controls_left + 32.0 } else { controls_left };

        let mut layer = div().size_full().relative();
        let mut pane_bg = p.paper;
        if let Some((picture, tint)) = wallpaper {
            layer = layer.child(picture);
            pane_bg = tint;
        }

        // Bottom-most full-window drag surface (behind the sidebar and the
        // pane). The pane occludes it, and the sidebar's controls occlude it,
        // so it is only hit on genuinely empty window chrome: the 5px seams
        // around the pane, the seam strip above it, and the base layer. That
        // makes the window grabbable from its edges anywhere.
        layer = layer.child(self.chrome_drag_surface("shell_main_drag", cx));

        // Base layer: sidebar column. Always mounted at a fixed 248px inner width
        // and clipped by the animated outer width, so it slides instead of popping.
        layer = layer.child(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .bottom(px(0.))
                .w(px(sidebar_w))
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .w(px(SIDEBAR_W))
                        .h_full()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _ev: &MouseDownEvent, _w, cx| {
                                this.dismiss_composer_menus(cx)
                            }),
                        )
                        .child(if in_settings { self.render_settings_rail(window, cx) } else { self.render_sidebar(window, cx) }),
                ),
        );

        // Floating main pane.
        let offline_banner = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .mb(px(12.))
            .pl(px(page::SIDE_PAD))
            .pr(px(12.))
            .py(px(6.))
            .bg(p.paper_raised)
            .border_y_1()
            .border_color(p.line)
            .child(widgets::icon(IconName::TriangleAlert, p.warning_text(), 16.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(p.ink)
                    .child("zWork can't reach its helper program. Trying again…"),
            )
            .child(page::button("offline_retry", "Reconnect", page::Kind::Secondary).small().on(&p, window, cx, |this, _w, _cx| this.reconnect()))
            .with_animation("offline_banner_in", Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |el, d| el.opacity(d));

        // View body: `fade-in 180ms` when the active view changes.
        let view_key = match self.view {
            View::Chat => "chat",
            View::Today => "today",
            View::Inbox => "inbox",
            View::Notes => "notes",
            View::Meetings => "meetings",
            View::Mail => "mail",
            View::Finance => "finance",
            View::Crew => "crew",
            View::Scheduled => "scheduled",
            View::Projects => "projects",
            View::Motes => "motes",
            View::Settings => "settings",
        };
        let view_body = div()
            .flex()
            .flex_1()
            .min_h(px(0.))
            .relative()
            .child(self.render_view(window, cx))
            .with_animation(
                motion::key("shell.view_in", view_key),
                Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth),
                |el, d| el.opacity(d),
            );

        let pane = div()
            .absolute()
            .top(px(seam))
            .right(px(seam))
            .bottom(px(seam))
            .left(px(pane_left))
            .flex()
            .flex_col()
            .bg(pane_bg)
            .rounded(px(if maximized { 0.0 } else { 14.0 }))
            .overflow_hidden()
            .border_1()
            .border_color(p.overlay_hairline)
            .map(|d| {
                let see_through = pane_bg.a < 1.0;
                if self.prefs.look.surface == "3d" {
                    d.shadow(crate::wallpaper::depth(&p, see_through))
                } else if see_through {
                    d // GPUI draws a shadow under the whole box, so it would dirty the wallpaper
                } else {
                    d.shadow_lg()
                }
            })
            // Clicking anywhere in the pane (outside an open composer popover,
            // whose wrapper stops propagation) dismisses open popovers.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _w, cx| this.dismiss_composer_menus(cx)),
            )
            // The pane owns the mouse inside its bounds: it hides the
            // full-window drag surface underneath (and blocks the sidebar's
            // base-layer hit area). Controls inside the pane are descendants
            // painted above this hitbox, so they are unaffected; empty pane
            // space is handled by `drag_band` (non-chat pages) instead.
            .occlude()
            // The banner sits below the window buttons, also in a chat.
            .when(!is_active_chat || offline, |d| d.child(self.drag_band(cx)))
            .when(offline, |d| d.child(offline_banner))
            .child(view_body);

        layer = layer.child(pane);

        // Mote menu (Motes page): window-level so the page's scroll clip can't
        // cut off the popover and the click-away backdrop dismisses it anywhere.
        if self.mote_menu_open && self.view == View::Motes {
            let pane_w = (window.viewport_size().width.as_f32() - pane_left - seam).max(300.0);
            layer = layer.child(self.mote_menu_overlay(pane_left, seam, pane_w, &p, cx));
        }

        // Account popover: window-level overlay so its panel clears the footer
        // border and the click-away backdrop can dismiss it from anywhere.
        if self.account_menu_open {
            layer = layer.child(self.account_menu_overlay(&p, window, cx));
        }

        // Window-level controls: search + sidebar toggle, pinned to the window
        // (they never slide with the pane; only the row's left inset animates).
        layer = layer.child(
            div()
                .absolute()
                .top(px(controls_top))
                .left(px(controls_left))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                // A recording shows here while the sidebar, which has its own, is closed.
                .children((!self.sidebar_open && !in_settings).then(|| self.meetings_indicator(true, window, cx)).flatten())
                .child(self.window_icon_button("win_search", IconName::Search, window, cx, |this, _w, cx| {
                    this.open_palette(_w, cx);
                }))
                .when(!in_settings, |d| {
                    d.child(self.window_icon_button(
                        "win_sidebar_toggle",
                        IconName::PanelLeft,
                        window,
                        cx,
                        |this, window, cx| this.toggle_sidebar(window, cx),
                    ))
                }),
        );

        // Crew member editor: a stage over the whole window, under the window's own buttons.
        layer = layer.children(self.render_crew_stage(window, cx));

        // Windows caption buttons, floating over the pane's top-right corner.
        // Added after the pane so their hitboxes paint last and always win the
        // hit test; the cells are `.occlude()`d so clicks never leak through to
        // the pane / drag band underneath. Maximized/fullscreen: flush square cells.
        layer = layer.child(self.chrome_caption_cluster(
            !maximized,
            40.0,
            if maximized { 0.0 } else { 14.0 },
            window,
            cx,
        ));

        // Chat row menu (export, delete): a window-level popover so the sidebar's
        // scroll clip cannot cut it off; anchored to the pressed ellipsis.
        let chat_menu = sidebar::chat_menu_entity(window, cx);
        if let Some(menu) = chat_menu.read(cx).clone() {
            layer = layer.child(self.render_chat_menu_overlay(&menu, chat_menu.clone(), &p, window, cx));
        }

        if self.palette_open {
            layer = layer.child(self.render_palette(pane_left, seam, window, cx));
        }
        if let Some(lb) = self.lightbox.clone() {
            layer = layer.child(self.render_lightbox(&lb, window, cx));
        }

        // New project dialog: window-level so it sits above captions and sidebar.
        if self.project_modal_open {
            layer = layer.child(self.render_new_project_modal(pane_left, seam, window, cx));
        }
        layer = layer.children(self.render_schedule_modal(window, cx));
        layer = layer.children(self.render_report(window, cx));

        if self.shortcuts_open {
            layer = layer.child(self.render_shortcuts_modal(window, cx));
        }

        // Connect your model dialog (opened from the composer's model menu).
        if self.model_connect_open {
            layer = layer.child(self.render_model_connect_modal(pane_left, seam, window, cx));
        }

        if let Some(menu) = self.render_menu(window, cx) {
            layer = layer.child(menu);
        }
        if let Some(question) = self.render_confirm(window, cx) {
            layer = layer.child(question);
        }

        // Full-screen profile picture crop editor (after choosing an image).
        if self.avatar_crop.is_some() {
            layer = layer.child(self.render_avatar_crop_overlay(window, cx));
        }

        // Signed in but the hosted models could not be set up: say so, with a retry.
        if let Some(msg) = self.cloud_sync_error.clone() {
            let bar = div()
                .max_w(px(620.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.error.opacity(0.30))
                .bg(p.paper_raised)
                .px(px(16.))
                .py(px(10.))
                .shadow_sm()
                .child(widgets::icon(IconName::TriangleAlert, p.error, 14.))
                .child(div().text_size(px(12.5)).text_color(p.ink).child(msg))
                .child(widgets::button("cloud_sync_retry", "Try again", widgets::BtnKind::Primary, &p, false, cx, |this, _w, cx| {
                    this.retry_cloud_sync(cx);
                }));
            layer = layer.child(
                div().absolute().top(px(52.)).left(px(0.)).right(px(0.)).flex().justify_center().child(bar),
            );
        }

        // Toast (bottom-center, floating; fades and rises in over 180ms).
        if let Some((msg, _)) = &self.toast {
            let msg = msg.clone();
            let anim_id = ElementId::NamedChild(Arc::new(ElementId::from("shell.toast_in")), msg.clone().into());
            let bubble = div()
                .max_w(px(620.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.line)
                .bg(p.paper_raised)
                .px(px(16.))
                .py(px(10.))
                .text_size(px(12.5))
                .text_color(p.ink)
                .shadow_sm()
                .child(msg)
                .with_animation(anim_id, Animation::new(motion::DUR_FADE).with_easing(motion::ease_smooth), |el, d| {
                    el.opacity(d).top(px(10.0 * (1.0 - d)))
                });
            layer = layer.child(
                div()
                    .absolute()
                    .bottom(px(22.))
                    .left(px(0.))
                    .right(px(0.))
                    .flex()
                    .justify_center()
                    .child(bubble),
            );
        }

        layer.into_any_element()
    }

    /// Windows 10/11 caption glyphs — 10×10, 1px strokes, no fill (TitleBar.tsx).
    /// Painted directly instead of via inline SVG data.
    fn caption_glyph(
        glyph: CaptionGlyph,
        color: Rgba,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) {
        paint_caption_glyph(glyph, color, bounds, window);
    }

    /// One caption cell (min / max / close).
    ///
    /// The interactive hit area and the painted face are separate so the hit
    /// target can reach the window edge while the hover fill stays inset by the
    /// pane's 5px seam:
    ///   * `inset == true` (main screen, TitleBar.tsx `inset`): 43px tall hit
    ///     cell with `pt(5px)`; the painted face is 46×38, and Close carries
    ///     `pr(5px)` with a `rounded-tr-14px` face that hugs the pane corner.
    ///   * `inset == false` (boot / login / onboarding, no pane): plain 46×40
    ///     cells with square corners.
    ///
    /// Hover colour fades over 100ms (`transition-colors duration-100`): min /
    /// max fade to `state-hover` with an `ink` glyph, Close fades to #c42b1c
    /// with a pure white glyph. The glyph is re-painted every frame with the
    /// animated colour, so it tracks the hover fade with no inherited colour.
    fn caption_cell(
        &self,
        id: &'static str,
        glyph: CaptionGlyph,
        close: bool,
        inset: bool,
        height: f32,
        corner: f32,
        max_enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = max_enabled || !matches!(glyph, CaptionGlyph::Max);
        let p = self.palette;
        let close_hover_bg = rgb(0xc42b1c);
        let close_hover_fg = rgb(0xffffff);
        let feel = motion::Feel::new(motion::key("shell.caption", id), window, cx);
        let fx = feel.sample_for(motion::DUR_CAPTION, window, cx);
        let (rest_bg, hover_bg, rest_fg, hover_fg) = if close {
            (motion::clear(close_hover_bg), close_hover_bg, p.ink_faint, close_hover_fg)
        } else {
            (motion::clear(p.overlay_hover), p.overlay_hover, p.ink_faint, p.ink)
        };
        let bg: Hsla = fx.mix(rest_bg, hover_bg);
        let fg: Rgba = fx.mix(rest_fg, hover_fg).to_rgb();
        let press_opacity = fx.press_opacity();

        let area = if close {
            WindowControlArea::Close
        } else if matches!(glyph, CaptionGlyph::Min) {
            WindowControlArea::Min
        } else {
            WindowControlArea::Max
        };

        let mut hit = div()
            .id(id)
            .flex()
            .flex_none()
            // Captions sit above the pane and its drag band: block the mouse
            // from reaching anything underneath.
            .occlude()
            // Real caption buttons: the platform hit-tests these as
            // HTMINBUTTON / HTMAXBUTTON / HTCLOSE, so Windows runs its own
            // minimize, maximize/restore-toggle and close handling.
            .when(enabled, |d| d.window_control_area(area).cursor_pointer())
            .when(inset, |d| d.h(px(43.)).pt(px(5.)))
            .when(!inset, |d| d.h(px(height)))
            // Close's own right seam: widens the hit area, not the painted face.
            .when(inset && close, |d| d.pr(px(5.)));
        if enabled {
            hit = hit
                .on_hover(feel.on_hover())
                .on_mouse_down(MouseButton::Left, feel.on_down())
                .on_mouse_up(MouseButton::Left, feel.on_up())
                .on_mouse_up_out(MouseButton::Left, feel.on_up());
        }
        // Platforms without native caption hit-testing click through to the
        // same window actions.
        #[cfg(not(target_os = "windows"))]
        let hit = if enabled {
            hit.on_click(cx.listener(move |_this, _ev: &ClickEvent, window, cx| {
                if close {
                    cx.quit();
                } else if matches!(glyph, CaptionGlyph::Min) {
                    window.minimize_window();
                } else if window.is_maximized() {
                    window.resize(window.window_bounds().get_bounds().size);
                } else {
                    window.zoom_window();
                }
            }))
        } else {
            hit
        };

        let face = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(46.))
            .when(inset, |d| d.h(px(38.)))
            .when(!inset, |d| d.h(px(height)))
            .bg(bg)
            .opacity(if enabled { press_opacity } else { 0.4 })
            .when(close && corner > 0.0, |d| d.rounded_tr(px(corner)))
            .child(
                canvas(
                    |_bounds, _window, _cx| {},
                    move |bounds, _state, window, _cx| {
                        Root::caption_glyph(glyph, fg, bounds, window);
                    },
                )
                .flex_none()
                .size(px(10.)),
            );

        hit.child(face).into_any_element()
    }

    /// Plain Windows caption cluster for early screens (boot / login /
    /// onboarding) that have no rounded pane: three 46×40 cells flush to the
    /// window's top-right corner, above the paper background. Kept under its
    /// original signature for the root `Render` impl.
    fn caption_buttons(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.chrome_caption_cluster(false, 40.0, 0.0, window, cx)
    }

    /// Caption cluster for the login card header (upstream `CardWindowControls`):
    /// 56px cells flush to the card's top-right corner, clipped by the card's
    /// rounded-2xl outline, so the buttons belong to the card instead of
    /// floating over its corner.
    fn card_caption_cluster(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if TRAFFIC_LIGHTS {
            return div().into_any_element();
        }
        div()
            .flex()
            .flex_none()
            .flex_row()
            .items_start()
            .child(self.caption_cell("cap_min", CaptionGlyph::Min, false, false, 56.0, 16.0, true, window, cx))
            .child(self.caption_cell("cap_max", CaptionGlyph::Max, false, false, 56.0, 16.0, false, window, cx))
            .child(self.caption_cell("cap_close", CaptionGlyph::Close, true, false, 56.0, 16.0, true, window, cx))
            .into_any_element()
    }

    /// Animated Windows caption cluster pinned to the window's top-right corner
    /// (TitleBar.tsx `WindowControls`): minimize, maximize/restore, close.
    /// `inset` fits it to the main pane's rounded corner / 5px seam.
    fn chrome_caption_cluster(
        &self,
        inset: bool,
        height: f32,
        corner: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if TRAFFIC_LIGHTS {
            return div().into_any_element();
        }
        div()
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .flex()
            .flex_row()
            .items_start()
            .child(self.caption_cell("cap_min", CaptionGlyph::Min, false, inset, height, corner, true, window, cx))
            .child(self.caption_cell("cap_max", CaptionGlyph::Max, false, inset, height, corner, true, window, cx))
            .child(self.caption_cell("cap_close", CaptionGlyph::Close, true, inset, height, corner, true, window, cx))
            .into_any_element()
    }

    fn render_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.view {
            View::Chat => self.render_chat(window, cx),
            View::Today => self.render_today(window, cx),
            View::Inbox => self.render_inbox(window, cx),
            View::Notes => self.render_notes(window, cx),
            View::Meetings => self.render_meetings(window, cx),
            View::Mail => self.render_mail(window, cx),
            View::Finance => self.render_finance(window, cx),
            View::Crew => self.render_crew(window, cx),
            View::Scheduled => self.render_scheduled(window, cx),
            View::Projects => self.render_projects(window, cx),
            View::Motes => self.render_motes(window, cx),
            View::Settings => self.render_settings(window, cx),
        }
    }

    fn render_boot(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        crate::ui::boot::render(self, window, cx)
    }
}

// ---------------------------------------------------------------------------
// Caption glyphs (painted directly; no SVG / inherited colour involved)
// ---------------------------------------------------------------------------

/// Windows 10/11 caption glyphs — 10×10, 1px strokes, no fill.
#[derive(Clone, Copy)]
enum CaptionGlyph {
    Min,
    Max,
    Close,
}

/// Paint a caption glyph into the scene at explicit 10×10 bounds with an
/// explicit colour.
///
/// Inline `svg().data(...)` glyphs rely on an alpha mask tinted by the element's
/// inherited text colour, which did not track the animated hover colour here and
/// left the captions invisible on dark surfaces. A `canvas` paint callback gets
/// the final `color` for the frame directly, so the glyph is always visible and
/// follows the 100ms hover fade in lock-step with the cell background.
///
/// Shapes mirror TitleBar.tsx:
///   * Min:   `M0.5 5h9` (10×1 bar across the middle)
///   * Max:   `<rect x="0.5" y="0.5" width="9" height="9"/>` (10×10 1px outline)
///   * Close: `M0.7 0.7 9.3 9.3M9.3 0.7 0.7 9.3` (two 1px diagonals)
fn paint_caption_glyph(glyph: CaptionGlyph, color: Rgba, bounds: Bounds<Pixels>, window: &mut Window) {
    let c: Hsla = color.into();
    // Snap the 10×10 box origin to whole logical pixels so axis-aligned 1px
    // strokes land on a single crisp pixel row / column at 100% scaling.
    let x = bounds.origin.x.as_f32().round();
    let y = bounds.origin.y.as_f32().round();
    let at = |dx: f32, dy: f32| point(px(x + dx), px(y + dy));
    let rect = |dx: f32, dy: f32, w: f32, h: f32| Bounds::new(at(dx, dy), size(px(w), px(h)));
    match glyph {
        CaptionGlyph::Min => {
            window.paint_quad(fill(rect(0.0, 4.5, 10.0, 1.0), c));
        }
        CaptionGlyph::Max => {
            // 10×10 outline built from four 1px bars (snapped crisp).
            window.paint_quad(fill(rect(0.0, 0.0, 10.0, 1.0), c));
            window.paint_quad(fill(rect(0.0, 9.0, 10.0, 1.0), c));
            window.paint_quad(fill(rect(0.0, 0.0, 1.0, 10.0), c));
            window.paint_quad(fill(rect(9.0, 0.0, 1.0, 10.0), c));
        }
        CaptionGlyph::Close => {
            let mut path = PathBuilder::stroke(px(1.0));
            path.move_to(at(0.7, 0.7));
            path.line_to(at(9.3, 9.3));
            path.move_to(at(9.3, 0.7));
            path.line_to(at(0.7, 9.3));
            if let Ok(path) = path.build() {
                window.paint_path(path, c);
            }
        }
    }
}
