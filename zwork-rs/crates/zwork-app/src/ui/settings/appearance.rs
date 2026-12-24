//! Settings → Appearance, after React's AppearanceSettings.tsx. The colors and
//! the wallpaper live in `appearance.rs` and `wallpaper.rs`; this page only
//! edits `prefs.scheme`, `prefs.own_colors` and `prefs.look`.

use std::sync::{Arc, OnceLock};

use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::theme::Theme;

use super::*;
use crate::appearance::{parse_hex, presets, schemes, Look, REPLY_FONTS, ThemeColors, CUSTOM_SCHEME, DEFAULT_SCHEME, WALLPAPERS};
use crate::ui::views::segmented;
use crate::wallpaper::{keep_picture, picture_path, thumbnail};

/// The kit's own parts (text cursor, selection, the color picker) in the
/// chosen palette. The default palette keeps the kit's look.
pub fn paint_kit(theme: &mut Theme, p: &Palette) {
    let (raised, ink) = (p.paper_raised.into(), p.ink.into());
    // The fill of text fields.
    theme.background = p.paper_sunken.into();
    theme.foreground = ink;
    theme.caret = ink;
    theme.selection = Rgba { a: 0.3, ..p.accent }.into();
    theme.muted = raised;
    theme.muted_foreground = p.ink_muted.into();
    theme.popover = p.paper.into();
    theme.popover_foreground = ink;
    theme.border = p.line.into();
    theme.input = p.line_strong.into();
    theme.ring = ink;
    theme.accent = raised;
    theme.accent_foreground = ink;
    theme.primary = ink;
    theme.primary_foreground = p.paper.into();
    theme.secondary = raised;
    theme.secondary_foreground = ink;
}

/// The color pickers on the page: accent, surface, text, then the three
/// dither colors, each with the hex it was last set to.
pub struct Pickers {
    states: Vec<(Entity<ColorPickerState>, String)>,
    _subs: Vec<Subscription>,
}

const PICKERS: [&str; 6] = ["Accent", "Surface", "Text", "Shadows", "Midtones", "Highlights"];

impl Pickers {
    fn new(window: &mut Window, cx: &mut Context<Root>) -> Self {
        let states: Vec<_> = PICKERS.iter().map(|_| (cx.new(|cx| ColorPickerState::new(window, cx)), String::new())).collect();
        let subs = (0..PICKERS.len())
            .map(|i| {
                cx.subscribe(&states[i].0, move |this: &mut Root, _, ev: &ColorPickerEvent, cx| {
                    let ColorPickerEvent::Change(Some(c)) = ev else { return };
                    this.color_picked(i, hex_of(Rgba::from(*c)), cx);
                })
            })
            .collect();
        Pickers { states, _subs: subs }
    }
}

/// A number with − and + around it.
struct Step {
    id: &'static str,
    title: &'static str,
    hint: &'static str,
    unit: &'static str,
    /// Lowest, highest, and how far one click goes.
    range: (i32, i32, i32),
    field: fn(&mut Look) -> &mut i32,
}

impl Root {
    fn save_look(&mut self, cx: &mut Context<Self>) {
        self.prefs.save(&self.prefs_path);
        self.settings_error = None;
        self.wallpaper.error = None;
        cx.notify();
    }

    /// The reply font and text size are not part of a theme: a preset stays marked.
    fn edit_text(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Look)) {
        let preset = self.prefs.look.preset.clone();
        self.edit_look(cx, f);
        self.prefs.look.preset = preset;
        self.save_look(cx);
    }

    /// Any edit makes the look the person's own, so no preset stays marked.
    fn edit_look(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Look)) {
        f(&mut self.prefs.look);
        self.prefs.look.preset = None;
        self.prefs.look = std::mem::take(&mut self.prefs.look).sanitized();
        self.save_look(cx);
    }

    fn apply_preset(&mut self, index: usize, cx: &mut Context<Self>) {
        let preset = &presets()[index];
        self.prefs.own_colors = preset.colors.clone();
        self.prefs.scheme = CUSTOM_SCHEME.into();
        // The reply font and text size are the person's, not the preset's.
        let Look { message_font, message_size, .. } = self.prefs.look.clone();
        self.prefs.look = Look { message_font, message_size, ..preset.look.clone() };
        self.save_look(cx);
        self.apply_theme(cx);
    }

    /// System, Light or Dark: zWork's own palette in that mode. A preset's
    /// wallpaper goes with the preset; one the person picked stays.
    pub fn apply_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        let look = &mut self.prefs.look;
        if look.preset.take().is_some() {
            let Look { message_font, message_size, .. } = look.clone();
            *look = Look { message_font, message_size, ..Look::default() };
        }
        self.prefs.scheme = DEFAULT_SCHEME.into();
        self.set_theme(mode, cx);
    }

    fn apply_scheme(&mut self, id: &str, cx: &mut Context<Self>) {
        self.prefs.scheme = id.into();
        self.prefs.look.preset = None;
        self.save_look(cx);
        self.apply_theme(cx);
    }

    /// The three colors on screen now: the person's own, or the palette's.
    fn shown_colors(&self) -> ThemeColors {
        if self.prefs.scheme == CUSTOM_SCHEME {
            return self.prefs.own_colors.clone();
        }
        let p = self.wallpaper.base.unwrap_or(self.palette);
        ThemeColors { accent: hex_of(p.accent), surface: hex_of(p.paper), text: hex_of(p.ink) }
    }

    fn color_picked(&mut self, index: usize, hex: String, cx: &mut Context<Self>) {
        if let Some(pickers) = &mut self.own_color_pickers {
            pickers.states[index].1 = hex.clone();
        }
        if index >= 3 {
            return self.edit_look(cx, |l| {
                *[&mut l.dither.back, &mut l.dither.front, &mut l.dither.highlight][index - 3] = hex;
            });
        }
        let mut own = self.shown_colors();
        *[&mut own.accent, &mut own.surface, &mut own.text][index] = hex;
        self.prefs.own_colors = own;
        self.apply_scheme(CUSTOM_SCHEME, cx);
    }

    fn choose_wallpaper(&mut self, cx: &mut Context<Self>) {
        let Some(picked) = rfd::FileDialog::new()
            .set_title("Choose a wallpaper")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
            .pick_file()
        else {
            return;
        };
        let to = picture_path(&self.prefs_path);
        cx.spawn(async move |this, cx| {
            let kept = cx.background_spawn(async move { keep_picture(&picked, &to) }).await;
            let _ = this.update(cx, |this, cx| match kept {
                Ok(()) => this.edit_look(cx, |l| l.wallpaper = "image".into()),
                Err(e) => {
                    this.wallpaper.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // -- the page -----------------------------------------------------------

    fn step_row(&self, s: Step, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (min, max, by) = s.range;
        let value = *(s.field)(&mut self.prefs.look.clone());
        let (id, field) = (s.id, s.field);
        let mut button = |label: &'static str, to: i32, off: bool| {
            let key = format!("{id}_{}", if to < 0 { "less" } else { "more" });
            widgets::button(SharedString::from(key), label, BtnKind::Secondary, &p, off, cx, move |this, _w, cx| {
                let step = |l: &mut Look| *field(l) = (*field(l) + to).clamp(min, max);
                if id == "text_size" { this.edit_text(cx, step) } else { this.edit_look(cx, step) }
            })
        };
        let control = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(button("−", -by, value <= min))
            .child(div().w(px(46.)).text_center().text_size(px(12.5)).text_color(p.ink).child(format!("{value}{}", s.unit)))
            .child(button("+", by, value >= max));
        self.setting_row(s.title, s.hint, control.into_any_element())
    }

    fn look_switch(&self, id: &'static str, title: &str, hint: &str, field: fn(&mut Look) -> &mut bool, cx: &mut Context<Self>) -> AnyElement {
        let on = *field(&mut self.prefs.look.clone());
        let control = widgets::toggle(id, on, &self.palette, cx, move |this, on, _w, cx| {
            this.edit_look(cx, |l| *field(l) = on);
        });
        self.setting_row(title, hint, control)
    }

    fn color_row(&mut self, first: usize, title: &str, hint: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let want = if first == 0 {
            let c = self.shown_colors();
            [c.accent, c.surface, c.text]
        } else {
            let d = &self.prefs.look.dither;
            [d.back.clone(), d.front.clone(), d.highlight.clone()]
        };
        let p = self.palette;
        let pickers = self.own_color_pickers.get_or_insert_with(|| Pickers::new(window, cx));
        let mut row = div().flex().flex_wrap().gap(px(14.));
        for (i, hex) in want.into_iter().enumerate() {
            let (state, last) = &mut pickers.states[first + i];
            if *last != hex {
                if let Some(c) = parse_hex(&hex) {
                    state.update(cx, |s, cx| s.set_value(c, window, cx));
                }
                *last = hex;
            }
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(px(12.))
                    .text_color(p.ink)
                    .child(ColorPicker::new(state).accessibility_label(PICKERS[first + i]))
                    .child(PICKERS[first + i]),
            );
        }
        self.setting_row(title, hint, row.into_any_element())
    }

    /// A small picture of a theme: its page and text over its wallpaper.
    #[allow(clippy::too_many_arguments)]
    fn preset_tile(&self, id: &str, label: &str, selected: bool, back: AnyElement, front: Palette, cx: &mut Context<Self>, pick: impl Fn(&mut Root, &mut Context<Root>) + 'static) -> AnyElement {
        let p = self.palette;
        let bar = |w: f32, a: f32| div().w(relative(w)).h(px(3.)).rounded_full().bg(alpha(front.ink, a));
        div()
            .id(SharedString::from(format!("look_{id}")))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(92.))
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .active(|s| s.opacity(0.92))
            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| pick(this, cx)))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_end()
                    .w_full()
                    .h(px(58.))
                    .p(px(6.))
                    .rounded(px(10.))
                    .overflow_hidden()
                    .border_2()
                    .border_color(if selected { p.ink } else { p.line })
                    .child(back)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(5.))
                            .w_full()
                            .h(px(32.))
                            .px(px(6.))
                            .rounded(px(4.))
                            .bg(front.paper)
                            .child(bar(0.75, 0.85))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(bar(0.5, 0.4))
                                    .child(div().size(px(8.)).rounded_full().bg(front.accent)),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if selected { p.ink } else { p.ink_muted })
                    .child(label.to_string()),
            )
            .into_any_element()
    }

    fn theme_tiles(&self, cx: &mut Context<Self>) -> Div {
        let fill = |c: Rgba| div().absolute().top(px(0.)).left(px(0.)).size_full().rounded(px(8.)).bg(c);
        let mut tiles = div().flex().flex_wrap().gap(px(10.)).w_full();
        for (mode, label) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
            let front = if mode == "dark" { Palette::dark() } else { Palette::light() };
            let back = fill(front.paper)
                .when(mode == "system", |d| d.child(fill(Palette::dark().paper).left(relative(0.5)).w(relative(0.5)).rounded_l(px(0.))))
                .into_any_element();
            let on = self.prefs.scheme == DEFAULT_SCHEME && self.prefs.theme == mode;
            tiles = tiles.child(self.preset_tile(mode, label, on, back, front, cx, move |this, cx| this.apply_mode(mode, cx)));
        }
        static COLORS: OnceLock<Vec<Palette>> = OnceLock::new();
        let colors = COLORS.get_or_init(|| presets().iter().map(|p| p.colors.palette()).collect());
        for (i, (preset, front)) in presets().iter().zip(colors).enumerate() {
            let back = match gradient_image(&preset.look.wallpaper) {
                Some(image) => image.absolute().top(px(0.)).left(px(0.)).into_any_element(),
                None => fill(front.paper).into_any_element(),
            };
            let on = self.prefs.look.preset.as_deref() == Some(preset.id);
            tiles = tiles.child(self.preset_tile(preset.id, preset.label, on, back, *front, cx, move |this, cx| this.apply_preset(i, cx)));
        }
        tiles
    }

    fn wallpaper_tiles(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let now = self.prefs.look.wallpaper.clone();
        let tile = move |id: &str, on: bool| {
            div()
                .id(SharedString::from(format!("wallpaper_{id}")))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(68.))
                .h(px(48.))
                .rounded(px(10.))
                .overflow_hidden()
                .border_2()
                .border_color(if on { p.ink } else { p.line })
                .bg(p.paper)
                .text_size(px(11.))
                .text_color(p.ink_muted)
                .text_center()
                .cursor_pointer()
                .active(|s| s.opacity(0.92))
        };
        let pick = |id: &'static str| {
            move |this: &mut Root, _: &ClickEvent, _: &mut Window, cx: &mut Context<Root>| {
                this.edit_look(cx, |l| l.wallpaper = id.into())
            }
        };
        let mut row = div().flex().flex_wrap().gap(px(8.)).py(px(14.));
        row = row.child(tile("none", now == "none").on_click(cx.listener(pick("none"))).child("None"));
        for g in &WALLPAPERS {
            row = row.child(tile(g.id, now == g.id).on_click(cx.listener(pick(g.id))).children(gradient_image(g.id)));
        }
        let has_picture = picture_path(&self.prefs_path).exists();
        if has_picture {
            row = row.child(tile("image", now == "image").on_click(cx.listener(pick("image"))).child("Your picture"));
        }
        row.child(
            tile("upload", false)
                .border_dashed()
                .on_click(cx.listener(|this, _: &ClickEvent, _w, cx| this.choose_wallpaper(cx)))
                .child(if has_picture { "Replace" } else { "Upload" }),
        )
    }

    pub(super) fn settings_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let look = self.prefs.look.clone();
        let scheme = self.prefs.scheme.clone();
        let own = scheme == CUSTOM_SCHEME;

        // -- Replies --------------------------------------------------------
        let options = REPLY_FONTS.map(|(id, label, _)| (id, label, None));
        let now = options.iter().map(|o| o.0).find(|f| *f == look.message_font).unwrap_or("sans");
        let fonts = segmented("reply_font", &options, &now, &p, cx, |this, font: &'static str, _w, cx| {
            this.edit_text(cx, |l| l.message_font = font.into());
        });
        let replies = settings_card(&p)
            .child(self.setting_row("Reply font", "The typeface zWork answers in.", fonts))
            .child(divider(&p))
            .child(self.step_row(Step { id: "text_size", title: "Chat text size", hint: "Replies and your own messages.", unit: "px", range: (13, 19, 1), field: |l| &mut l.message_size }, cx));

        // -- Colors ---------------------------------------------------------
        let hint = if own && self.prefs.own_colors.text_adjusted() {
            "The text color was adjusted so it stays readable on this surface."
        } else {
            "Three colors set the whole app. Changing one makes this your own theme."
        };
        let mut colors = settings_card(&p).child(self.color_row(0, "Colors", hint, window, cx)).child(divider(&p));
        let mut chips = div().flex().flex_wrap().gap(px(8.)).pb(px(14.));
        for s in schemes() {
            let label = if s.id == DEFAULT_SCHEME { "zWork (default)" } else { s.label.as_str() };
            let kind = if s.id == scheme { BtnKind::Primary } else { BtnKind::Secondary };
            chips = chips.child(widgets::button(SharedString::from(format!("scheme_{}", s.id)), label, kind, &p, false, cx, move |this, _w, cx| {
                this.apply_scheme(&s.id, cx);
            }));
        }
        let both = schemes().iter().any(|s| s.id == scheme && s.light.is_some() && s.dark.is_some());
        let mode = if both && scheme != DEFAULT_SCHEME {
            let options = [("system", "Auto", None), ("light", "Light", None), ("dark", "Dark", None)];
            let now = options.iter().map(|o| o.0).find(|m| *m == self.prefs.theme).unwrap_or("system");
            segmented("scheme_mode", &options, &now, &p, cx, |this, mode: &'static str, _w, cx| this.set_theme(mode, cx))
        } else {
            div().into_any_element()
        };
        colors = colors
            .child(self.setting_row("More palettes", "Ready-made color schemes from popular editors and apps.", mode))
            .child(chips);

        // -- Wallpaper ------------------------------------------------------
        let on = look.wallpaper != "none";
        let mut wall = settings_card(&p).child(self.wallpaper_tiles(cx)).children(self.wallpaper.error.clone().map(|e| div().pb(px(12.)).child(super::connectors::error_line(&p, e))));
        let mut rows: Vec<AnyElement> = Vec::new();
        if on {
            rows.push(self.step_row(Step { id: "wp_opacity", title: "Wallpaper opacity", hint: "Lower lets the surface color through.", unit: "%", range: (10, 100, 10), field: |l| &mut l.opacity }, cx));
            rows.push(self.step_row(Step { id: "wp_blur", title: "Wallpaper blur", hint: "", unit: "px", range: (0, 24, 2), field: |l| &mut l.blur }, cx));
            rows.push(self.look_switch("wp_fade", "Fade", "Blend the wallpaper into the surface color toward one edge.", |l| &mut l.fade.on, cx));
            if look.fade.on {
                let options = [("top", "Top", None), ("bottom", "Bottom", None), ("left", "Left", None), ("right", "Right", None)];
                let now = options.iter().map(|o| o.0).find(|d| *d == look.fade.dir).unwrap_or("bottom");
                let control = segmented("wp_fade_dir", &options, &now, &p, cx, |this, dir: &'static str, _w, cx| {
                    this.edit_look(cx, |l| l.fade.dir = dir.into());
                });
                rows.push(self.setting_row("Fade toward", "", control));
                rows.push(self.step_row(Step { id: "wp_fade_at", title: "Fade starts at", hint: "", unit: "%", range: (0, 100, 10), field: |l| &mut l.fade.at }, cx));
            }
            let hint = if self.wallpaper.pane_raised() {
                "Kept a little more solid than this, so text stays readable over the wallpaper."
            } else {
                "Lower shows more wallpaper; higher is easier to read."
            };
            rows.push(self.step_row(Step { id: "pane", title: "Panel opacity", hint, unit: "%", range: (50, 100, 5), field: |l| &mut l.pane }, cx));
            rows.push(self.look_switch("wp_dither", "Dithering", "Turns the wallpaper into a pattern of pixels, like an old print or screen.", |l| &mut l.dither.on, cx));
        }
        if on && look.dither.on {
            let options = [(2, "2×2", None), (4, "4×4", None), (8, "8×8", None)];
            let control = segmented("dither_pattern", &options, &look.dither.pattern, &p, cx, |this, n, _w, cx| {
                this.edit_look(cx, |l| l.dither.pattern = n);
            });
            rows.push(self.setting_row("Pattern", "Larger patterns give smoother shading.", control));
            rows.push(self.step_row(Step { id: "dither_size", title: "Pixel size", hint: "", unit: "px", range: (1, 8, 1), field: |l| &mut l.dither.size }, cx));
            rows.push(self.step_row(Step { id: "dither_steps", title: "Color levels", hint: "Fewer levels look bolder.", unit: "", range: (2, 8, 1), field: |l| &mut l.dither.steps }, cx));
            rows.push(self.look_switch("dither_invert", "Invert", "", |l| &mut l.dither.invert, cx));
            rows.push(self.look_switch("dither_original", "Keep the wallpaper's colors", "Off paints the pattern in the three colors below.", |l| &mut l.dither.original, cx));
            if !look.dither.original {
                rows.push(self.color_row(3, "Pattern colors", "", window, cx));
            }
        }
        let options = [("flat", "Flat", None), ("3d", "3D", None)];
        let now = if look.surface == "3d" { "3d" } else { "flat" };
        let control = segmented("surface_style", &options, &now, &p, cx, |this, s: &'static str, _w, cx| {
            this.edit_look(cx, |l| l.surface = s.into());
        });
        rows.push(self.setting_row("Surface style", "3D adds a lit edge and soft depth to the main panel.", control));
        for row in rows {
            wall = wall.child(divider(&p)).child(row);
        }

        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(&p, "Appearance", "Theme, colors, wallpaper, and how see-through the panels are."))
            .child(group(&p, "Theme", Some("Pick a look. System follows your computer's light or dark setting."), settings_card(&p).py(px(14.)).child(self.theme_tiles(cx))))
            .child(group(&p, "Replies", None, replies))
            .child(group(&p, "Colors", None, colors))
            .child(group(&p, "Wallpaper", Some("A gradient or your own picture behind the sidebar and chat."), wall))
            .into_any_element()
    }
}

fn gradient_image(id: &str) -> Option<Img> {
    static THUMBS: OnceLock<Vec<Arc<RenderImage>>> = OnceLock::new();
    let i = WALLPAPERS.iter().position(|g| g.id == id)?;
    let thumb = THUMBS.get_or_init(|| WALLPAPERS.iter().map(thumbnail).collect())[i].clone();
    Some(img(thumb).size_full().object_fit(ObjectFit::Fill).rounded(px(8.)))
}

pub(crate) fn hex_of(c: Rgba) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8
    )
}
