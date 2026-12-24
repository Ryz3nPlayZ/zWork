//! Draws the wallpaper behind the sidebar and the chat panel: a gradient or
//! the person's picture, with opacity, blur, fade and dithering, plus how
//! see-through the panels over it may be before text gets hard to read.
//!
//! GPUI can't blur what is behind a panel or draw three-color gradients, so
//! the whole picture is made here, off the main thread, and shown as one image.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use gpui_kit::prelude::*;
use gpui_kit::*;
use image::{imageops, ImageDecoder, Rgba as Px, RgbaImage};

use crate::app::Root;
use crate::appearance::{contrast, luminance, mix, parse_hex, readable, wallpaper, Dither, Gradient, Look, TEXT, UI};
use crate::theme::Palette;

/// The person's picture, kept next to prefs.json.
pub fn picture_path(prefs: &Path) -> PathBuf {
    prefs.with_file_name("wallpaper.jpg")
}

/// Everything the finished image depends on. A different job means: draw again.
#[derive(Clone, PartialEq)]
struct Job {
    look: Look,
    palette: Palette,
    /// Size in device pixels, and how many of those make a screen point.
    size: (u32, u32),
    scale: f32,
    picture: Option<(PathBuf, SystemTime)>,
}

struct Drawn {
    image: Arc<RenderImage>,
    fit: Fit,
}

/// Panel tints, and the palette with text adjusted to stay readable over them.
#[derive(Clone, Copy)]
struct Fit {
    /// The sidebar and the pane, 0–1. Never less than the text needs.
    side: f32,
    pane: f32,
    palette: Palette,
}

#[derive(Default)]
pub struct State {
    /// The palette before [`Fit`] adjusts it.
    pub base: Option<Palette>,
    drawn: Option<(Job, Drawn)>,
    busy: bool,
    /// Why the picked picture can't be used.
    pub error: Option<String>,
}

impl State {
    /// The pane had to be more solid than asked, or text would be hard to read.
    pub fn pane_raised(&self) -> bool {
        self.drawn.as_ref().is_some_and(|(job, d)| d.fit.pane > job.look.pane as f32 / 100.0 + 0.001)
    }
}

impl Root {
    /// The wallpaper with the sidebar's tint on it, and the pane's tint.
    /// Starts drawing a new one when the look, theme or window size changed;
    /// until it is ready the old one is stretched to fit.
    pub fn wallpaper_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<(AnyElement, Rgba)> {
        let look = &self.prefs.look;
        let picture = (look.wallpaper == "image")
            .then(|| picture_path(&self.prefs_path))
            .and_then(|p| Some((p.clone(), std::fs::metadata(&p).ok()?.modified().ok()?)));
        if picture.is_none() && wallpaper(&look.wallpaper).is_none() {
            if let Some((_, old)) = self.wallpaper.drawn.take() {
                cx.drop_image(old.image, Some(window));
            }
            self.palette = self.wallpaper.base.unwrap_or(self.palette);
            return None;
        }
        let scale = window.scale_factor();
        let device = |v: Pixels| ((v.as_f32() * scale).round() as u32).max(1);
        let size = window.viewport_size();
        let base = self.wallpaper.base.unwrap_or(self.palette);
        let job = Job {
            // Text settings and the preset's name don't change the picture.
            look: Look { message_size: 0, message_font: String::new(), preset: None, ..look.clone() },
            palette: base,
            size: (device(size.width), device(size.height)),
            scale,
            picture,
        };
        if !self.wallpaper.busy && self.wallpaper.drawn.as_ref().is_none_or(|(old, _)| *old != job) {
            self.wallpaper.busy = true;
            let work = job.clone();
            cx.spawn_in(window, async move |this, cx| {
                let drawn = cx.background_spawn(async move { draw(&work) }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.wallpaper.busy = false;
                    if let Some((_, old)) = this.wallpaper.drawn.replace((job, drawn)) {
                        cx.drop_image(old.image, Some(window));
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        let (drawn_for, drawn) = self.wallpaper.drawn.as_ref()?;
        // Right after a theme change the old picture is still up; its text fixes
        // belong to the old theme.
        self.palette = if drawn_for.palette == base { drawn.fit.palette } else { base };
        let fill = || div().absolute().top(px(0.)).left(px(0.)).size_full();
        let layer = fill()
            .child(img(drawn.image.clone()).size_full().object_fit(ObjectFit::Fill))
            .child(fill().bg(Rgba { a: drawn.fit.side, ..base.paper_sidebar }));
        Some((layer.into_any_element(), Rgba { a: drawn.fit.pane, ..base.paper }))
    }
}

/// Surface style "3D": a lit top edge and soft depth on the main panel. A
/// see-through panel gets no drop shadow: GPUI would show it through the panel.
pub fn depth(p: &Palette, see_through: bool) -> Vec<BoxShadow> {
    let white = |a: f32| hsla(0., 0., 1., a);
    let (top, edge, drop) = if p.is_dark {
        (white(0.08), white(0.04), hsla(0., 0., 0., 0.6))
    } else {
        (white(0.14), Rgba { a: 0.05, ..p.ink }.into(), Rgba { a: 0.35, ..p.shadow }.into())
    };
    let mut shadows = vec![
        BoxShadow::new(px(0.), px(12.), drop).blur_radius(px(32.)).spread_radius(px(-12.)),
        BoxShadow::new(px(0.), px(0.), edge).spread_radius(px(1.)).inset(),
        BoxShadow::new(px(0.), px(1.), top).inset(),
    ];
    if see_through {
        shadows.remove(0);
    }
    shadows
}

/// A small picture of a gradient, for Settings.
pub fn thumbnail(g: &Gradient) -> Arc<RenderImage> {
    finished(paint_gradient(g, 92, 58))
}

fn finished(mut img: RgbaImage) -> Arc<RenderImage> {
    for p in img.pixels_mut() {
        p.0.swap(0, 2); // GPUI wants BGRA
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

fn draw(job: &Job) -> Drawn {
    let img = paint(job);
    Drawn { fit: fit(&img, job), image: finished(img) }
}

fn px_of(c: Rgba) -> Px<u8> {
    Px([c.r, c.g, c.b, 1.0].map(|v| (v * 255.0).round() as u8))
}

fn color_of(p: &Px<u8>) -> Rgba {
    let [r, g, b, _] = p.0.map(|v| v as f32 / 255.0);
    Rgba { r, g, b, a: 1.0 }
}

fn paint(job: &Job) -> RgbaImage {
    let (w, h) = job.size;
    let look = &job.look;
    let blur = look.blur as f32 * job.scale;
    // How many device pixels share one color. Soft pictures are drawn small and
    // stretched by the graphics card; a dither pattern needs its exact pixels.
    let cell = if look.dither.on {
        (look.dither.size as f32 * job.scale).round().max(1.0) as u32
    } else if blur >= 8.0 || job.picture.is_none() {
        4
    } else {
        1
    };
    let (cw, ch) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut img = match (&job.picture, wallpaper(&look.wallpaper)) {
        (Some((path, _)), _) => open_picture(path)
            .map(|p| fill(&p, cw, ch))
            .unwrap_or_else(|_| RgbaImage::from_pixel(cw, ch, px_of(job.palette.paper))),
        (None, Some(g)) => paint_gradient(g, cw, ch),
        (None, None) => RgbaImage::from_pixel(cw, ch, px_of(job.palette.paper)),
    };
    let mut drawn_cell = cell;
    if look.dither.on {
        dither(&mut img, &look.dither);
        let small = img;
        img = RgbaImage::from_fn(w, h, |x, y| *small.get_pixel(x / cell, y / cell));
        drawn_cell = 1;
    }
    if blur > 0.0 {
        img = imageops::fast_blur(&img, blur / drawn_cell as f32);
    }
    // Over the surface color: how strong it is, and the fade toward one edge.
    let (opacity, at) = (look.opacity as f32 / 100.0, look.fade.at as f32 / 100.0);
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let paper = job.palette.paper;
    if opacity < 1.0 || look.fade.on {
        for (x, y, p) in img.enumerate_pixels_mut() {
            let (x, y) = ((x as f32 + 0.5) / iw, (y as f32 + 0.5) / ih);
            let along = match look.fade.dir.as_str() {
                "top" => 1.0 - y,
                "left" => 1.0 - x,
                "right" => x,
                _ => y,
            };
            let faded = if look.fade.on { ((along - at) / (1.0 - at).max(0.001)).clamp(0.0, 1.0) } else { 0.0 };
            *p = px_of(mix(paper, color_of(p), opacity * (1.0 - faded)));
        }
    }
    img
}

/// CSS `linear-gradient(<angle>deg, …)`.
fn paint_gradient(g: &Gradient, w: u32, h: u32) -> RgbaImage {
    let (dx, dy) = (g.angle.to_radians().sin(), -g.angle.to_radians().cos());
    let (fw, fh) = (w as f32, h as f32);
    let half = ((fw * dx).abs() + (fh * dy).abs()) / 2.0;
    let [a, b, c] = g.stops.map(rgb);
    let mid = g.mid / 100.0;
    RgbaImage::from_fn(w, h, |x, y| {
        let along = (x as f32 + 0.5 - fw / 2.0) * dx + (y as f32 + 0.5 - fh / 2.0) * dy;
        let t = (along / half / 2.0 + 0.5).clamp(0.0, 1.0);
        px_of(if t < mid { mix(a, b, t / mid) } else { mix(b, c, (t - mid) / (1.0 - mid)) })
    })
}

/// Bayer threshold matrix of size n (power of two), values in 0–1.
fn bayer(n: usize) -> Vec<Vec<f32>> {
    let mut m = vec![vec![0usize]];
    while m.len() < n {
        let s = m.len();
        let quadrant = [[0, 2], [3, 1]];
        m = (0..s * 2).map(|y| (0..s * 2).map(|x| m[y % s][x % s] * 4 + quadrant[y / s][x / s]).collect()).collect();
    }
    m.iter().map(|row| row.iter().map(|v| (*v as f32 + 0.5) / (n * n) as f32).collect()).collect()
}

/// Ordered (Bayer) dithering in place.
fn dither(img: &mut RgbaImage, d: &Dither) {
    let n = d.pattern as usize;
    let m = bayer(n);
    let levels = (d.steps - 1) as f32;
    let color = |hex: &str| parse_hex(hex).unwrap_or(rgb(0));
    let (back, front, highlight) = (color(&d.back), color(&d.front), color(&d.highlight));
    let ramp: Vec<Px<u8>> = (0..d.steps)
        .map(|k| {
            let t = k as f32 / levels;
            px_of(if t < 0.5 { mix(back, front, t * 2.0) } else { mix(front, highlight, (t - 0.5) * 2.0) })
        })
        .collect();
    for (x, y, p) in img.enumerate_pixels_mut() {
        let threshold = m[y as usize % n][x as usize % n];
        let level = |v: f32| (v * levels + threshold).floor().min(levels);
        if d.original {
            for c in &mut p.0[..3] {
                let v = if d.invert { 255 - *c } else { *c } as f32 / 255.0;
                *c = (level(v) / levels * 255.0).round() as u8;
            }
        } else {
            let l = (0.2126 * p.0[0] as f32 + 0.7152 * p.0[1] as f32 + 0.0722 * p.0[2] as f32) / 255.0;
            *p = ramp[level(if d.invert { 1.0 - l } else { l }) as usize];
        }
    }
}

/// Starts from the tints the web app uses, and makes them more solid only as
/// far as the text needs over the darkest and lightest parts of the picture.
fn fit(img: &RgbaImage, job: &Job) -> Fit {
    let p = job.palette;
    let mut seen: Vec<Rgba> = img.pixels().step_by((img.len() / 4 / 20_000).max(1)).map(color_of).collect();
    seen.sort_by(|a, b| luminance(*a).total_cmp(&luminance(*b)));
    // In a photo, skip the last half percent: one odd pixel shouldn't make the panels solid.
    let edge = if job.picture.is_some() { seen.len() / 200 } else { 0 };
    let ends = [seen[edge], seen[seen.len() - 1 - edge]];

    let solid_enough = |surface: Rgba, behind: [Rgba; 2], wanted: f32| {
        let mut a = wanted;
        while a < 1.0 && behind.iter().any(|b| contrast(p.ink_soft, mix(*b, surface, a)) < TEXT + 0.5) {
            a += 0.01;
        }
        a.min(1.0)
    };
    let wanted = job.look.pane as f32 / 100.0;
    let side = solid_enough(p.paper_sidebar, ends, if job.look.dither.on { wanted.max(0.8) } else { (wanted - 0.45).max(0.0) });
    let sides = ends.map(|b| mix(b, p.paper_sidebar, side));
    let pane = solid_enough(p.paper, sides, wanted);
    let panes = sides.map(|b| mix(b, p.paper, pane));

    let mut palette = p;
    // Quieter text gets closer to the main text color where it needs to. The 0.1
    // is for colors between the two ends, which can come out slightly worse.
    for (c, min) in [(&mut palette.ink_muted, TEXT + 0.1), (&mut palette.ink_faint, UI)] {
        for _ in 0..20 {
            if sides.iter().chain(&panes).all(|b| contrast(*c, *b) >= min) {
                break;
            }
            *c = mix(*c, p.ink, 0.1);
        }
    }
    for c in [&mut palette.success, &mut palette.warning, &mut palette.error, &mut palette.info] {
        // The default light theme's status colors are pale on purpose.
        if contrast(*c, p.paper) >= TEXT - 0.01 {
            *c = panes.iter().fold(*c, |c, b| readable(*b, c, TEXT));
        }
    }
    Fit { side, pane, palette }
}

// ---------------------------------------------------------------------------
// The person's picture
// ---------------------------------------------------------------------------

/// Any picture zWork can read, turned the way the camera held it.
fn open_picture(path: &Path) -> image::ImageResult<image::DynamicImage> {
    let mut decoder = image::ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let turn = decoder.orientation()?;
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(turn);
    Ok(picture)
}

/// The middle of the picture, cut to the window's shape and then scaled. Cutting first keeps a
/// very thin picture from being blown up whole.
fn fill(picture: &image::DynamicImage, w: u32, h: u32) -> RgbaImage {
    let (pw, ph) = (picture.width() as u64, picture.height() as u64);
    let (w64, h64) = (w.max(1) as u64, h.max(1) as u64);
    let cut_w = pw.min((ph * w64).div_ceil(h64)).max(1);
    let cut_h = ph.min((pw * h64).div_ceil(w64)).max(1);
    let cut = picture.crop_imm(((pw - cut_w) / 2) as u32, ((ph - cut_h) / 2) as u32, cut_w as u32, cut_h as u32);
    cut.resize_exact(w, h, imageops::FilterType::Triangle).into_rgba8()
}

/// More than a 200-megapixel photo takes once opened.
const MOST_BYTES: u64 = 1_000_000_000;

fn too_big(path: &Path) -> bool {
    let size = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).ok().and_then(|r| r.into_decoder().ok()).map(|d| d.total_bytes());
    size.is_some_and(|bytes| bytes > MOST_BYTES)
}

/// Copies a picked picture in as a JPEG of at most 2560 px a side.
pub fn keep_picture(from: &Path, to: &Path) -> Result<(), String> {
    let known = image::ImageReader::open(from).and_then(|r| r.with_guessed_format()).ok().and_then(|r| r.format());
    if known.is_none() {
        return Err("That file isn't a picture. Choose a JPEG or PNG.".into());
    }
    if too_big(from) {
        return Err("That picture is too big for zWork. Choose a smaller one.".into());
    }
    let picture = open_picture(from).map_err(|_| "zWork couldn't open that picture. Try a JPEG or PNG.")?;
    let picture = if picture.width().max(picture.height()) > 2560 {
        picture.resize(2560, 2560, imageops::FilterType::Triangle)
    } else {
        picture
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode_image(&picture.into_rgb8())
        .map_err(|_| "zWork couldn't open that picture. Try a JPEG or PNG.")?;
    std::fs::write(to, jpeg).map_err(|e| format!("zWork couldn't save that picture: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{presets, WALLPAPERS};
    use core::prelude::v1::test;

    fn job(look: Look, palette: Palette, size: (u32, u32)) -> Job {
        Job { look, palette, size, scale: 1.0, picture: None }
    }

    /// The text that sits right on the panels, over every pixel of the wallpaper.
    #[test]
    fn text_stays_readable_over_every_wallpaper() {
        let mut jobs: Vec<(String, Job)> = Vec::new();
        for size in [(590, 380), (430, 280)] {
            for p in presets().iter().filter(|p| p.look.wallpaper != "none") {
                jobs.push((p.id.into(), job(p.look.clone(), p.colors.palette(), size)));
            }
            // The worst a person can pick: any gradient, thinnest panels, either mode.
            for g in &WALLPAPERS {
                for palette in [Palette::light(), Palette::dark()] {
                    let look = Look { wallpaper: g.id.into(), pane: 50, ..Look::default() };
                    jobs.push((format!("{} dark={}", g.id, palette.is_dark), job(look, palette, size)));
                }
            }
        }
        let mut low = Vec::new();
        for (name, job) in &jobs {
            let img = paint(job);
            let f = fit(&img, job);
            let mut worst = [f32::MAX; 4];
            for px in img.pixels().step_by(7) {
                let side = mix(color_of(px), job.palette.paper_sidebar, f.side);
                for bg in [side, mix(side, job.palette.paper, f.pane)] {
                    for (w, c) in worst.iter_mut().zip([f.palette.ink, f.palette.ink_soft, f.palette.ink_muted]) {
                        *w = w.min(contrast(c, bg));
                    }
                }
                // A step that waits for an OK, hovered: orange text on an orange tint.
                let waiting = mix(mix(side, job.palette.paper, f.pane), f.palette.warning, 0.1);
                worst[3] = worst[3].min(contrast(f.palette.warning_text(), waiting));
            }
            println!("{name}: side {:.2} pane {:.2} worst {worst:.2?}", f.side, f.pane);
            if worst.iter().any(|w| *w < TEXT - 0.02) {
                low.push(format!("{name}: {worst:.2?}"));
            }
        }
        assert!(low.is_empty(), "{low:#?}");
    }

    #[test]
    fn a_very_thin_picture_fills_the_window_quickly() {
        let thin = |w, h| image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x.max(y) * 255 / w.max(h)) as u8; 3])));
        for (w, h) in [(3, 4000), (4000, 3), (1, 1), (1080, 2400)] {
            let img = fill(&thin(w, h), 1180, 760);
            assert_eq!(img.dimensions(), (1180, 760));
            // The middle of the picture is what shows.
            assert!(img.get_pixel(590, 380).0[0].abs_diff(127) < 8 || w == 1, "{w}x{h}");
        }
    }

    #[test]
    fn a_picture_that_would_fill_the_memory_is_refused() {
        // A BMP that says it is 60,000 by 60,000 pixels.
        let mut bmp = b"BM".to_vec();
        for n in [54u32, 0, 54, 40, 60_000, 60_000, 1 | (24 << 16), 0, 0, 0, 0, 0, 0] {
            bmp.extend(n.to_le_bytes());
        }
        let dir = std::env::temp_dir();
        let (from, to) = (dir.join(format!("zwork-big-{}.bmp", std::process::id())), dir.join("zwork-big-out.jpg"));
        std::fs::write(&from, bmp).unwrap();
        let kept = keep_picture(&from, &to);
        let _ = std::fs::remove_file(&from);
        assert!(kept.unwrap_err().contains("too big"));
    }

    #[test]
    fn gradients_run_from_the_first_color_to_the_last() {
        let dune = wallpaper("dune").unwrap();
        let img = paint_gradient(dune, 300, 200);
        let near = |a: &Px<u8>, b: u32| a.0.iter().zip(px_of(rgb(b)).0).all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(near(img.get_pixel(0, 0), dune.stops[0]) && near(img.get_pixel(299, 199), dune.stops[2]));
    }

    #[test]
    fn dither_uses_only_its_colors_and_fade_ends_in_paper() {
        let mut look = presets().iter().find(|p| p.id == "riso").unwrap().look.clone();
        let img = paint(&job(look.clone(), Palette::light(), (64, 48)));
        let allowed = [0xf6efe3, 0xe5533d, 0x2b4fa0].map(|c| px_of(rgb(c)));
        assert!(img.pixels().all(|p| allowed.contains(p)));
        assert_eq!(bayer(2), vec![vec![0.125, 0.625], vec![0.875, 0.375]]);

        look.dither.on = false;
        look.fade = crate::appearance::Fade { on: true, dir: "right".into(), at: 0 };
        let img = paint(&job(look, Palette::light(), (400, 40)));
        let (last, paper) = (img.get_pixel(img.width() - 1, 5), px_of(Palette::light().paper));
        assert!(last.0.iter().zip(paper.0).all(|(a, b)| a.abs_diff(b) <= 2), "{last:?} {paper:?}");
    }

    #[test]
    fn a_picked_picture_is_shrunk_and_anything_else_is_refused() {
        let dir = std::env::temp_dir().join(format!("zwork-wp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (big, notes, out) = (dir.join("big.png"), dir.join("notes.txt"), dir.join("wallpaper.jpg"));
        RgbaImage::from_pixel(3000, 30, Px([200, 40, 40, 255])).save(&big).unwrap();
        std::fs::write(&notes, "just some text").unwrap();
        assert_eq!(keep_picture(&notes, &out).unwrap_err(), "That file isn't a picture. Choose a JPEG or PNG.");
        let fake = dir.join("fake.png");
        std::fs::write(&fake, "just some text").unwrap();
        assert_eq!(keep_picture(&fake, &out).unwrap_err(), "zWork couldn't open that picture. Try a JPEG or PNG.");
        assert!(!out.exists());
        keep_picture(&big, &out).unwrap();
        assert_eq!(image::image_dimensions(&out).unwrap().0, 2560);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
