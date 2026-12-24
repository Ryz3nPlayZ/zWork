//! What the app looks like: ready-made palettes, the person's own three
//! colors, theme presets and the wallpaper look. Pure data and color math;
//! `wallpaper.rs` draws it and `ui/settings/appearance.rs` edits it.
//!
//! Names, defaults and limits are React's (`app/src/lib/themes/`,
//! `app/src/lib/wallpaper.ts`). `themes.json` is `COLOR_SCHEMES` from
//! `presets.ts`, exported as is.

use std::sync::OnceLock;

use gpui_kit::{rgb, Rgba};
use serde::{Deserialize, Serialize};

use crate::theme::Palette;

pub const DEFAULT_SCHEME: &str = "parchment";
pub const CUSTOM_SCHEME: &str = "custom";

/// WCAG AA: body text, and large text or UI parts.
pub const TEXT: f32 = 4.5;
pub const UI: f32 = 3.0;

// ---------------------------------------------------------------------------
// Color math
// ---------------------------------------------------------------------------

/// WCAG relative luminance, 0–1.
pub fn luminance(c: Rgba) -> f32 {
    let f = |x: f32| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// t = 0 → a, t = 1 → b. Negative t pushes away from b.
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let f = |a: f32, b: f32| (a + (b - a) * t).clamp(0.0, 1.0);
    Rgba { r: f(a.r, b.r), g: f(a.g, b.g), b: f(a.b, b.b), a: 1.0 }
}

fn is_dark_surface(surface: Rgba) -> bool {
    luminance(surface) < 0.18
}

/// `color` moved toward white or black until it reads on `surface` at `min`:1.
/// A color that already does comes back unchanged.
pub fn readable(surface: Rgba, color: Rgba, min: f32) -> Rgba {
    let toward = if is_dark_surface(surface) { rgb(0xffffff) } else { rgb(0x000000) };
    let mut c = color;
    for _ in 0..20 {
        if contrast(surface, c) >= min {
            break;
        }
        c = mix(c, toward, 0.15);
    }
    c
}

/// "#rrggbb" → color.
pub fn parse_hex(hex: &str) -> Option<Rgba> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u32::from_str_radix(h, 16).ok().map(rgb)
}

// ---------------------------------------------------------------------------
// Ready-made palettes
// ---------------------------------------------------------------------------

/// One variant's colors, each "R G B".
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    paper: String,
    paper_soft: String,
    paper_raised: String,
    paper_sunken: String,
    paper_sidebar: String,
    ink: String,
    ink_soft: String,
    ink_muted: String,
    ink_faint: String,
    line: String,
    line_soft: String,
    line_strong: String,
    accent: String,
    shadow: String,
    success: String,
    warning: String,
    error: String,
    info: String,
}

#[derive(Debug, Deserialize)]
pub struct Scheme {
    pub id: String,
    pub label: String,
    pub group: String,
    pub light: Option<Tokens>,
    pub dark: Option<Tokens>,
}

/// React's `COLOR_SCHEMES`, in its order.
pub fn schemes() -> &'static [Scheme] {
    static ALL: OnceLock<Vec<Scheme>> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("themes.json")).expect("themes.json is checked by a test"))
}

/// "R G B" → color.
fn triplet(s: &str) -> Rgba {
    let mut n = s.split_whitespace().map(|x| x.parse::<f32>().unwrap_or(0.0) / 255.0);
    let mut next = || n.next().unwrap_or(0.0);
    Rgba { r: next(), g: next(), b: next(), a: 1.0 }
}

impl Tokens {
    fn palette(&self, dark: bool) -> Palette {
        let t = triplet;
        finish(
            Palette {
                paper: t(&self.paper),
                paper_soft: t(&self.paper_soft),
                paper_raised: t(&self.paper_raised),
                paper_sunken: t(&self.paper_sunken),
                paper_sidebar: t(&self.paper_sidebar),
                ink: t(&self.ink),
                ink_soft: t(&self.ink_soft),
                ink_muted: t(&self.ink_muted),
                ink_faint: t(&self.ink_faint),
                line: t(&self.line),
                line_soft: t(&self.line_soft),
                line_strong: t(&self.line_strong),
                accent: t(&self.accent),
                success: t(&self.success),
                warning: t(&self.warning),
                error: t(&self.error),
                info: t(&self.info),
                shadow: t(&self.shadow),
                ..if dark { Palette::dark() } else { Palette::light() }
            },
            dark,
        )
    }
}

/// The see-through colors follow the text color. Some published palettes have
/// status colors and hints too pale to read; those are deepened, not left out.
fn finish(mut p: Palette, dark: bool) -> Palette {
    let base = if dark { Palette::dark() } else { Palette::light() };
    let ink = |a: f32| Rgba { a, ..p.ink };
    (p.overlay_hover, p.overlay_selected, p.overlay_hairline) =
        (ink(base.overlay_hover.a), ink(base.overlay_selected.a), ink(base.overlay_hairline.a));
    p.shadow.a = base.shadow.a;
    p.ink_faint = readable(p.paper, p.ink_faint, UI);
    for c in [&mut p.success, &mut p.warning, &mut p.error, &mut p.info] {
        *c = readable(p.paper, *c, TEXT);
    }
    p
}

// ---------------------------------------------------------------------------
// Three colors of your own
// ---------------------------------------------------------------------------

/// A theme built from three colors; every other token is mixed from these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeColors {
    pub accent: String,
    pub surface: String,
    pub text: String,
}

impl Default for ThemeColors {
    fn default() -> Self {
        colors("#c9825b", "#f2f0e8", "#302e28")
    }
}

fn colors(accent: &str, surface: &str, text: &str) -> ThemeColors {
    ThemeColors { accent: accent.into(), surface: surface.into(), text: text.into() }
}

impl ThemeColors {
    fn parse(&self) -> Option<(Rgba, Rgba, Rgba)> {
        Some((parse_hex(&self.accent)?, parse_hex(&self.surface)?, parse_hex(&self.text)?))
    }

    /// The text color was too close to the surface, so another one is shown.
    pub fn text_adjusted(&self) -> bool {
        self.parse().is_some_and(|(_, s, t)| readable(s, t, TEXT) != t)
    }

    pub fn palette(&self) -> Palette {
        let Some((accent, s, picked)) = self.parse() else { return ThemeColors::default().palette() };
        let dark = is_dark_surface(s);
        let t = readable(s, picked, TEXT);
        let raised = mix(s, t, 0.05);
        // Status colors aren't part of a three-color theme.
        let [success, warning, error, info] =
            if dark { [0x6ebe8c, 0xdeaa5a, 0xeb786e, 0x78a5e6] } else { [0x2e7d50, 0xb07014, 0xbe3c32, 0x3264aa] }.map(rgb);
        finish(
            Palette {
                paper: s,
                paper_soft: mix(s, t, 0.025),
                paper_raised: raised,
                paper_sunken: mix(s, t, -0.03),
                paper_sidebar: mix(s, t, 0.035),
                ink: t,
                ink_soft: mix(t, s, 0.18),
                // Raised is the surface closest to the text, so passing there passes on every surface.
                ink_muted: readable(raised, mix(t, s, 0.38), TEXT),
                ink_faint: mix(t, s, 0.55),
                line: mix(s, t, 0.12),
                line_soft: mix(s, t, 0.08),
                line_strong: mix(s, t, 0.2),
                accent,
                success,
                warning,
                error,
                info,
                shadow: if dark { rgb(0) } else { mix(t, rgb(0), 0.4) },
                ..if dark { Palette::dark() } else { Palette::light() }
            },
            dark,
        )
    }
}

/// The colors on screen. A palette with only a light or a dark version is
/// always shown in that one.
pub fn palette(scheme: &str, own: &ThemeColors, dark: bool) -> Palette {
    if scheme == CUSTOM_SCHEME {
        return own.palette();
    }
    let found = schemes().iter().find(|s| s.id == scheme && s.id != DEFAULT_SCHEME);
    match found.map(|s| (&s.light, &s.dark)) {
        Some((_, Some(d))) if dark => d.palette(true),
        Some((Some(l), _)) => l.palette(false),
        Some((None, Some(d))) => d.palette(true),
        _ if dark => Palette::dark(),
        _ => Palette::light(),
    }
}

// ---------------------------------------------------------------------------
// Wallpaper and panels
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Fade {
    pub on: bool,
    /// "top" | "bottom" | "left" | "right"
    pub dir: String,
    /// 0–100 %
    pub at: i32,
}

impl Default for Fade {
    fn default() -> Self {
        Fade { on: false, dir: "bottom".into(), at: 40 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Dither {
    pub on: bool,
    /// 2, 4 or 8
    pub pattern: i32,
    /// Size of one dither pixel, in screen points, 1–8.
    pub size: i32,
    /// Color levels, 2–8.
    pub steps: i32,
    pub invert: bool,
    /// Keep the picture's own colors instead of the three below.
    pub original: bool,
    pub back: String,
    pub front: String,
    pub highlight: String,
}

impl Default for Dither {
    fn default() -> Self {
        Dither {
            on: false,
            pattern: 4,
            size: 2,
            steps: 4,
            invert: false,
            original: true,
            back: "#14181c".into(),
            front: "#4f7a6a".into(),
            highlight: "#e4efe6".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Look {
    /// "none" | "image" | a [`WALLPAPERS`] id
    pub wallpaper: String,
    /// 10–100 %
    pub opacity: i32,
    /// 0–24 px
    pub blur: i32,
    pub fade: Fade,
    pub dither: Dither,
    /// Panel opacity, 50–100 %
    pub pane: i32,
    /// "flat" | "3d"
    pub surface: String,
    /// A [`REPLY_FONTS`] id
    pub message_font: String,
    /// Chat text size, 13–19 px
    pub message_size: i32,
    /// The [`presets`] entry this came from; none once edited.
    pub preset: Option<String>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            wallpaper: "none".into(),
            opacity: 100,
            blur: 0,
            fade: Fade::default(),
            dither: Dither::default(),
            pane: 85,
            surface: "flat".into(),
            message_font: "sans".into(),
            message_size: 15,
            preset: None,
        }
    }
}

impl Look {
    /// Font and size of chat text.
    pub fn reply_style(&self) -> (&'static str, f32) {
        let font = REPLY_FONTS.iter().find(|(id, ..)| *id == self.message_font).map_or("Inter", |f| f.2);
        (font, self.message_size as f32)
    }

    /// Every field checked and clamped.
    pub fn sanitized(mut self) -> Look {
        let d = Look::default();
        if self.wallpaper != "image" && wallpaper(&self.wallpaper).is_none() {
            self.wallpaper = d.wallpaper;
        }
        self.opacity = self.opacity.clamp(10, 100);
        self.blur = self.blur.clamp(0, 24);
        self.pane = self.pane.clamp(50, 100);
        self.message_size = self.message_size.clamp(13, 19);
        if !["top", "bottom", "left", "right"].contains(&self.fade.dir.as_str()) {
            self.fade.dir = d.fade.dir;
        }
        self.fade.at = self.fade.at.clamp(0, 100);
        let t = &mut self.dither;
        if ![2, 4, 8].contains(&t.pattern) {
            t.pattern = d.dither.pattern;
        }
        t.size = t.size.clamp(1, 8);
        t.steps = t.steps.clamp(2, 8);
        for (hex, fallback) in
            [(&mut t.back, d.dither.back), (&mut t.front, d.dither.front), (&mut t.highlight, d.dither.highlight)]
        {
            if parse_hex(hex).is_none() {
                *hex = fallback;
            }
        }
        if self.surface != "3d" {
            self.surface = d.surface;
        }
        if !REPLY_FONTS.iter().any(|(id, ..)| *id == self.message_font) {
            self.message_font = d.message_font;
        }
        self
    }
}

pub struct Gradient {
    pub id: &'static str,
    pub label: &'static str,
    /// CSS degrees: 0 points up, turning clockwise.
    pub angle: f32,
    /// First, middle and last color; the middle one sits at `mid` %.
    pub stops: [u32; 3],
    pub mid: f32,
}

const fn gradient(id: &'static str, label: &'static str, angle: f32, stops: [u32; 3], mid: f32) -> Gradient {
    Gradient { id, label, angle, stops, mid }
}

pub const WALLPAPERS: [Gradient; 8] = [
    gradient("dawn", "Dawn", 135., [0xf6d5c3, 0xe9b8c9, 0xb9c3e8], 45.),
    gradient("meadow", "Meadow", 160., [0xdfe9c8, 0xa9cfb4, 0x7fb3b0], 50.),
    gradient("tide", "Tide", 150., [0xcfe3f2, 0x8fb8d9, 0x5b84b8], 55.),
    gradient("dune", "Dune", 140., [0xf3e3c3, 0xddb98c, 0xb98a63], 55.),
    gradient("dusk", "Dusk", 160., [0x3a3550, 0x6b4e71, 0xc07a6a], 50.),
    gradient("night", "Night", 160., [0x10141f, 0x1d2a44, 0x2e3f5c], 55.),
    gradient("aurora", "Aurora", 200., [0x0e1a1c, 0x1f5a52, 0x5b3f7a], 45.),
    gradient("ember", "Ember", 170., [0x1a0f0d, 0x5a2416, 0xc2582c], 55.),
];

pub fn wallpaper(id: &str) -> Option<&'static Gradient> {
    WALLPAPERS.iter().find(|g| g.id == id)
}

/// id, name, font. The web app names a list of fonts per choice; this is the
/// one from that list each system comes with.
pub const REPLY_FONTS: [(&str, &str, &str); 4] = [
    ("sans", "Inter", "Inter"),
    ("system", "System", ".SystemUIFont"),
    ("serif", "Serif", if cfg!(target_os = "macos") { "Palatino" } else if cfg!(windows) { "Palatino Linotype" } else { "DejaVu Serif" }),
    ("mono", "Mono", if cfg!(target_os = "macos") { "Menlo" } else if cfg!(windows) { "Consolas" } else { "DejaVu Sans Mono" }),
];

pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub colors: ThemeColors,
    pub look: Look,
}

/// React's `THEME_PRESETS`, in its order.
pub fn presets() -> &'static [Preset] {
    static ALL: OnceLock<Vec<Preset>> = OnceLock::new();
    ALL.get_or_init(|| {
        let p = |id, label, [a, s, t]: [&str; 3], wallpaper: &str, pane| Preset {
            id,
            label,
            colors: colors(a, s, t),
            look: Look { wallpaper: wallpaper.into(), pane, preset: Some(id.to_string()), ..Look::default() },
        };
        let solid = |mut p: Preset| {
            p.look.surface = "3d".into();
            p
        };
        let dithered = |mut p: Preset, [back, front, highlight]: [&str; 3], size| {
            let (back, front, highlight) = (back.into(), front.into(), highlight.into());
            p.look.dither = Dither { on: true, original: false, back, front, highlight, size, steps: 3, ..Dither::default() };
            p
        };
        let mut frost = solid(p("frost", "Frost", ["#3d88b8", "#f2f6fa", "#1d2939"], "tide", 78));
        frost.look.blur = 12;
        let mut ember = p("ember", "Ember", ["#e47a3c", "#1c1412", "#f2e3d7"], "ember", 84);
        ember.look.fade = Fade { on: true, dir: "top".into(), at: 30 };
        vec![
            p("paper", "Paper", ["#3f3f46", "#f8f6f1", "#1f1f1f"], "none", 85),
            p("dune", "Dune", ["#b8733f", "#f4ecdc", "#3b2f22"], "dune", 82),
            p("tide", "Tide", ["#2f74b5", "#eef3f8", "#1c2a38"], "tide", 82),
            p("meadow", "Meadow", ["#4c8a4a", "#f0f4ea", "#24311f"], "meadow", 82),
            p("blossom", "Blossom", ["#c0567c", "#f8eff2", "#3a2830"], "dawn", 80),
            frost,
            p("graphite", "Graphite", ["#a1a8b3", "#1c1d20", "#e7e7e9"], "none", 85),
            p("night", "Night", ["#7aa2f7", "#141823", "#dfe6f2"], "night", 84),
            solid(p("violet", "Violet hour", ["#a98bf0", "#1d1828", "#ece4fa"], "dusk", 82)),
            ember,
            solid(p("aurora", "Aurora", ["#5fd0b0", "#111a1b", "#dcefea"], "aurora", 80)),
            dithered(p("phosphor", "Phosphor", ["#46e07a", "#0c120d", "#c4f2cc"], "aurora", 86), ["#0c120d", "#1f6b35", "#7cf29b"], 3),
            dithered(p("riso", "Riso", ["#e5533d", "#f6efe3", "#2a2320"], "dawn", 84), ["#f6efe3", "#e5533d", "#2b4fa0"], 2),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const STATUS: [&str; 4] = ["success", "warning", "error", "info"];

    fn status(p: &Palette) -> [Rgba; 4] {
        [p.success, p.warning, p.error, p.info]
    }

    /// Every palette a person can pick, by name.
    fn all() -> Vec<(String, Palette)> {
        let own = ThemeColors::default();
        let mut out = Vec::new();
        for s in schemes() {
            for (dark, tokens) in [(false, &s.light), (true, &s.dark)] {
                if tokens.is_some() {
                    out.push((format!("{}/{}", s.id, if dark { "dark" } else { "light" }), palette(&s.id, &own, dark)));
                }
            }
        }
        out.extend(presets().iter().map(|p| (format!("preset {}", p.id), p.colors.palette())));
        out
    }

    fn surfaces(p: &Palette) -> [Rgba; 4] {
        [p.paper, p.paper_raised, p.paper_sunken, p.paper_sidebar]
    }

    /// sRGB → OKLCH hue in degrees and chroma (Björn Ottosson's OKLab).
    fn ok_hue(c: Rgba) -> (f32, f32) {
        let lin = |x: f32| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
        let (r, g, b) = (lin(c.r), lin(c.g), lin(c.b));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        (bb.atan2(a).to_degrees().rem_euclid(360.0), a.hypot(bb))
    }

    #[test]
    fn a_mention_reads_on_a_mid_grey_custom_scheme() {
        // Surfaces either side of the dark/light cut-off pull the blue both ways.
        for surface in ["#757575", "#7a7a7a", "#808080", "#858585"] {
            let p = ThemeColors { accent: "#3264aa".into(), surface: surface.into(), text: "#000000".into() }.palette();
            for bg in surfaces(&p) {
                let r = contrast(p.info_text(), mix(bg, p.info, p.mention_tint()));
                // Where no blue reads, it falls back to the scheme's own text colour.
                assert!(r >= TEXT - 0.01 || p.info_text() == p.ink, "{surface}: {r:.2}");
            }
        }
    }

    #[test]
    fn text_is_readable_in_every_palette() {
        let mut low = Vec::new();
        for (name, p) in all() {
            let mut check = |what: &str, fg: Rgba, bg: Rgba, min: f32| {
                let r = contrast(fg, bg);
                // 0.01: the published values are rounded to whole numbers.
                if r < min - 0.01 {
                    low.push(format!("{name}: {what} {r:.2}, needs {min}"));
                }
            };
            for bg in surfaces(&p) {
                check("ink", p.ink, bg, TEXT);
                check("ink_soft", p.ink_soft, bg, TEXT);
                check("ink_muted", p.ink_muted, bg, TEXT);
                for tint in [0.1, 0.15] {
                    check("ink on a red tint", p.ink, mix(bg, p.error, tint), TEXT);
                }
                check("gain text", p.success_text(), bg, TEXT);
                check("loss text", p.error_text(), bg, TEXT);
                check("warning text", p.warning_text(), bg, TEXT);
                check("mention text", p.info_text(), mix(bg, p.info, p.mention_tint()), TEXT);
            }
            // A step that waits for an OK, at rest and hovered.
            for tint in [0.05, 0.1] {
                check("waiting step", p.warning_text(), mix(p.paper, p.warning, tint), TEXT);
            }
            // The default light theme's status colors and hints are pale on
            // purpose in both apps (React lists them in contrast-baseline.json).
            if name != "parchment/light" {
                check("ink_faint", p.ink_faint, p.paper, UI);
                for (n, c) in STATUS.iter().zip(status(&p)) {
                    check(n, c, p.paper, TEXT);
                }
            }
            check("accent", p.accent, p.paper, UI);
        }
        assert!(low.is_empty(), "{low:#?}");
    }

    #[test]
    fn status_colors_stay_apart_on_the_color_wheel() {
        // Known in React too (contrast-baseline.json); nothing may join them.
        let known = ["catppuccin-frappe/dark warning error", "catppuccin-latte/light warning error", "gruvbox/dark success warning"];
        let mut close = Vec::new();
        for (name, p) in all() {
            let c = status(&p).map(ok_hue);
            for i in 0..4 {
                for j in i + 1..4 {
                    // Near-gray colors have no meaningful hue; contrast covers them.
                    if c[i].1 < 0.04 || c[j].1 < 0.04 {
                        continue;
                    }
                    let gap = (c[i].0 - c[j].0).abs();
                    if gap.min(360.0 - gap) < 30.0 {
                        close.push(format!("{name} {} {}", STATUS[i], STATUS[j]));
                    }
                }
            }
        }
        close.sort();
        assert_eq!(close, known);
    }

    #[test]
    fn own_colors_stay_readable() {
        for (a, s, t) in [
            ("#2f6fde", "#ffffff", "#767676"),
            ("#2f6fde", "#f4efe2", "#3a3a3a"),
            ("#e0a030", "#1e1e1e", "#8a8a8a"),
            ("#e0a030", "#20242c", "#e6e6e6"),
            ("#808080", "#808080", "#808080"),
        ] {
            let p = colors(a, s, t).palette();
            for bg in surfaces(&p) {
                assert!(contrast(p.ink_muted, bg) >= TEXT - 0.01 || s == t, "{s} {t}: {}", contrast(p.ink_muted, bg));
                assert!(contrast(p.ink, bg) >= UI, "{s} {t}: {}", contrast(p.ink, bg));
            }
        }
        assert!(colors("#000000", "#ffffff", "#eeeeee").text_adjusted());
        assert!(!ThemeColors::default().text_adjusted());
    }

    #[test]
    fn a_palette_with_one_version_ignores_light_and_dark() {
        let own = ThemeColors::default();
        assert!(palette("dracula", &own, false).is_dark);
        assert!(!palette("catppuccin-latte", &own, true).is_dark);
        assert!(palette("github", &own, true).is_dark && !palette("github", &own, false).is_dark);
        // One that no longer exists falls back to the default.
        assert_eq!(palette("gone", &own, false).paper, Palette::light().paper);
    }

    #[test]
    fn a_damaged_look_is_put_back_in_range() {
        let raw = r##"{"wallpaper":"../x","opacity":0,"blur":99,"fade":{"dir":"up","at":-3},"pane":1,
            "dither":{"pattern":3,"size":0,"steps":99,"back":"red"},"surface":"4d","messageFont":"x","messageSize":99}"##;
        let look = serde_json::from_str::<Look>(raw).unwrap().sanitized();
        let d = Look::default();
        assert_eq!((look.wallpaper, look.opacity, look.blur, look.pane), (d.wallpaper, 10, 24, 50));
        assert_eq!((look.fade.dir, look.fade.at, look.message_size), (d.fade.dir, 0, 19));
        assert_eq!((look.dither.pattern, look.dither.size, look.dither.steps, look.dither.back), (4, 1, 8, d.dither.back));
        assert_eq!((look.surface, look.message_font), (d.surface, d.message_font));
    }
}
