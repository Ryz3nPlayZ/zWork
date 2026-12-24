//! Parchment design tokens from `app/src/index.css` (light + dark).

use gpui_kit::{rgb, Rgba};

use crate::appearance;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub paper: Rgba,
    pub paper_soft: Rgba,
    pub paper_raised: Rgba,
    pub paper_sunken: Rgba,
    pub paper_sidebar: Rgba,
    pub ink: Rgba,
    pub ink_soft: Rgba,
    pub ink_muted: Rgba,
    pub ink_faint: Rgba,
    pub line: Rgba,
    pub line_soft: Rgba,
    pub line_strong: Rgba,
    pub accent: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    pub info: Rgba,
    pub overlay_hover: Rgba,
    pub overlay_selected: Rgba,
    pub overlay_hairline: Rgba,
    pub shadow: Rgba,
    pub chart_1: Rgba,
    pub chart_2: Rgba,
    pub chart_3: Rgba,
    pub chart_4: Rgba,
    pub chart_5: Rgba,
    pub is_dark: bool,
}

impl Palette {
    pub fn light() -> Self {
        Palette {
            paper: rgb(0xf2f0e8),
            paper_soft: rgb(0xeeEce4),
            paper_raised: rgb(0xeae8e0),
            paper_sunken: rgb(0xf6f4ec),
            paper_sidebar: rgb(0xeceae2),
            ink: rgb(0x302e28),
            ink_soft: rgb(0x504c44),
            ink_muted: rgb(0x6a665d),
            ink_faint: rgb(0x9b968a),
            line: rgb(0xdad6ca),
            line_soft: rgb(0xe4e0d4),
            line_strong: rgb(0xc8c4b8),
            accent: rgb(0x302e28),
            success: rgb(0x10b981),
            warning: rgb(0xf59e0b),
            error: rgb(0xef4444),
            info: rgb(0x3b82f6),
            overlay_hover: gpui_kit::rgba(0x302e2810),
            overlay_selected: gpui_kit::rgba(0x302e281a),
            overlay_hairline: gpui_kit::rgba(0x302e281f),
            shadow: gpui_kit::rgba(0x1e1c1814),
            chart_1: rgb(0x3a6db0),
            chart_2: rgb(0xc8602a),
            chart_3: rgb(0x23977c),
            chart_4: rgb(0xa87d0c),
            chart_5: rgb(0x8a5cc0),
            is_dark: false,
        }
    }

    pub fn dark() -> Self {
        Palette {
            paper: rgb(0x161618),
            paper_soft: rgb(0x1a1a1d),
            paper_raised: rgb(0x1f1f22),
            paper_sunken: rgb(0x121214),
            paper_sidebar: rgb(0x141416),
            ink: rgb(0xececea),
            ink_soft: rgb(0xd5d5d3),
            ink_muted: rgb(0xa0a09d),
            ink_faint: rgb(0x6c6c6a),
            line: rgb(0x2d2d31),
            line_soft: rgb(0x28282c),
            line_strong: rgb(0x3e3e42),
            accent: rgb(0xececea),
            success: rgb(0x34d399),
            warning: rgb(0xfbbf24),
            error: rgb(0xf87171),
            info: rgb(0x60a5fa),
            overlay_hover: gpui_kit::rgba(0xececea12),
            overlay_selected: gpui_kit::rgba(0xececea1f),
            overlay_hairline: gpui_kit::rgba(0xececea26),
            shadow: gpui_kit::rgba(0x00000040),
            chart_1: rgb(0x5b93dd),
            chart_2: rgb(0xe0763c),
            chart_3: rgb(0x2fb393),
            chart_4: rgb(0xba8c2a),
            chart_5: rgb(0xa885e0),
            is_dark: true,
        }
    }

    /// Green for text. The status tokens are too pale to read on the light
    /// theme's beige, so there they are deepened toward ink.
    pub fn success_text(&self) -> Rgba {
        self.status_text(self.success, 0.55)
    }

    /// Red for text, see [`Palette::success_text`].
    pub fn error_text(&self) -> Rgba {
        self.status_text(self.error, 0.4)
    }

    /// Orange for text, see [`Palette::success_text`].
    pub fn warning_text(&self) -> Rgba {
        self.status_text(self.warning, 0.65)
    }

    /// How strongly an @mention's pill is tinted with `info` (more on dark, where a
    /// light tint barely shows).
    pub fn mention_tint(&self) -> f32 {
        if self.is_dark { 0.24 } else { 0.16 }
    }

    /// Blue for an @mention, readable on its tint over any surface of the scheme;
    /// plain ink where no blue is (a custom scheme with surfaces either side of mid-grey).
    pub fn info_text(&self) -> Rgba {
        let surfaces = [self.paper, self.paper_raised, self.paper_sunken, self.paper_sidebar]
            .map(|bg| appearance::mix(bg, self.info, self.mention_tint()));
        let mut c = if self.is_dark { self.info } else { self.info.blend(self.ink.opacity(0.4)) };
        for bg in surfaces {
            c = appearance::readable(bg, c, appearance::TEXT);
        }
        if surfaces.iter().all(|bg| appearance::contrast(*bg, c) >= appearance::TEXT) { c } else { self.ink }
    }

    fn status_text(&self, c: Rgba, toward_ink: f32) -> Rgba {
        let c = if self.is_dark { c } else { c.blend(self.ink.opacity(toward_ink)) };
        appearance::readable(self.paper_raised, c, appearance::TEXT)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::contrast;
    use core::prelude::v1::test;

    #[test]
    fn gain_and_loss_text_is_readable_on_cards() {
        for p in [Palette::light(), Palette::dark()] {
            // The last one is a hovered step that waits for an OK.
            for bg in [p.paper, p.paper_raised, p.paper_raised.blend(p.overlay_hover), p.paper.blend(p.warning.opacity(0.10))] {
                for text in [p.success_text(), p.error_text(), p.warning_text()] {
                    let ratio = contrast(text, bg);
                    assert!(ratio >= 4.5, "{ratio:.2}:1 for {text:?} on {bg:?}");
                }
            }
        }
    }
}
