//! The crew's faces, as the current app draws them: exported by
//! `scripts/crew-faces.mjs`, a column per kind and a row per colour.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use gpui_kit::gpui::{prelude::*, *};
use image::RgbaImage;

use crate::appearance::parse_hex;

/// The kinds of face, in the order of the sheet's columns.
pub(crate) const FACES: [&str; 18] = [
    "clover", "flower", "triangle", "square", "blob", "ghost", "circle", "drop", "star", "droid", "mech", "alien", "hexagon", "cat", "cloud", "pill",
    "pebble", "puddle",
];
/// The colors a member can have, as in the React editor. They are saved with the member.
pub(crate) const COLORS: [&str; 8] = ["#d97757", "#52796f", "#6d597a", "#3a6ea5", "#b5651d", "#a44a3f", "#2a9d8f", "#c9a227"];
/// One face on the sheet. It is drawn half as large again as its box, so antennas fit.
const CELL: u32 = 144;
const ROOM: f32 = 1.5;
/// Faces bigger than this (the editor's stage) share one picture, made at the stage's largest size.
const BIG: f32 = 64.;
const BIG_SIDE: u32 = (220. * ROOM) as u32;

static SHEET: LazyLock<RgbaImage> = LazyLock::new(|| {
    image::load_from_memory(include_bytes!("../../assets/crew-faces.png")).map(|i| i.to_rgba8()).unwrap_or_default()
});

fn picture(col: usize, row: usize, size: u32) -> Arc<RenderImage> {
    static DONE: LazyLock<Mutex<HashMap<(usize, usize, u32), Arc<RenderImage>>>> = LazyLock::new(Default::default);
    // The stage's big pictures (about 1.7 MB each) are kept only for the last few faces shown.
    static BIG_SEEN: Mutex<Vec<(usize, usize, u32)>> = Mutex::new(Vec::new());
    let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
    if size == BIG_SIDE && !done.contains_key(&(col, row, size)) {
        let mut seen = BIG_SEEN.lock().unwrap_or_else(|e| e.into_inner());
        seen.push((col, row, size));
        if seen.len() > 4 {
            done.remove(&seen.remove(0));
        }
    }
    done.entry((col, row, size))
        .or_insert_with(|| {
            let mut face = image::imageops::crop_imm(&*SHEET, col as u32 * CELL, row as u32 * CELL, CELL, CELL).to_image();
            let big = size * 2 > CELL * 2;
            if big {
                bleed(&mut face);
            }
            // Twice the pixels, for sharp screens.
            let mut face = image::imageops::resize(&face, size * 2, size * 2, image::imageops::FilterType::Triangle);
            if big {
                // The sheet's edges are hard; blown up they show steps, so soften them by about one sheet pixel.
                face = image::imageops::blur(&face, size as f32 * 2. / CELL as f32 * 0.5);
            }
            face.pixels_mut().for_each(|p| p.0.swap(0, 2)); // GPUI wants BGRA
            Arc::new(RenderImage::new(vec![image::Frame::new(face)]))
        })
        .clone()
}

/// Gives see-through pixels near the face the colour of the face's edge, so softening it leaves no dark rim.
fn bleed(face: &mut RgbaImage) {
    let (w, h) = face.dimensions();
    // Nearly clear pixels can hold any colour, so they take a solid neighbour's too.
    let mut done: Vec<bool> = face.pixels().map(|p| p[3] >= 128).collect();
    for _ in 0..4 {
        let (src, was) = (face.clone(), done.clone());
        for y in 0..h {
            for x in 0..w {
                if was[(y * w + x) as usize] {
                    continue;
                }
                let near = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)].into_iter().map(|(dx, dy)| (x as i32 + dx, y as i32 + dy)).find(|&(nx, ny)| {
                    (0..w as i32).contains(&nx) && (0..h as i32).contains(&ny) && was[(ny as u32 * w + nx as u32) as usize]
                });
                if let Some((nx, ny)) = near {
                    let n = src.get_pixel(nx as u32, ny as u32);
                    let a = face.get_pixel(x, y)[3];
                    face.put_pixel(x, y, image::Rgba([n[0], n[1], n[2], a]));
                    done[(y * w + x) as usize] = true;
                }
            }
        }
    }
}

/// The sheet's row for a colour; another app's crew file can hold any colour.
fn nearest(color: &str) -> usize {
    let Some(want) = parse_hex(color) else { return 0 };
    let far = |c: &str| parse_hex(c).map_or(f32::MAX, |c| (c.r - want.r).powi(2) + (c.g - want.g).powi(2) + (c.b - want.b).powi(2));
    (0..COLORS.len()).min_by(|a, b| far(COLORS[*a]).total_cmp(&far(COLORS[*b]))).unwrap_or(0)
}

/// A member's face in a box of `size`. An unknown kind gets the first one.
pub(crate) fn crew_face(avatar: &str, color: &str, size: f32) -> Div {
    let col = FACES.iter().position(|f| *f == avatar).unwrap_or(0);
    let row = nearest(color);
    let side = (size * ROOM).round();
    let made = if size > BIG { BIG_SIDE } else { side as u32 };
    div().relative().flex_none().size(px(size)).child(
        img(picture(col, row, made)).absolute().left(px(size * -0.25)).top(px(size * -0.35)).size(px(side)),
    )
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_sheet_holds_every_face_in_every_colour() {
        assert_eq!(SHEET.dimensions(), (CELL * FACES.len() as u32, CELL * COLORS.len() as u32));
        for col in 0..FACES.len() as u32 {
            for row in 0..COLORS.len() as u32 {
                assert!(SHEET.get_pixel(col * CELL + CELL / 2, row * CELL + CELL * 56 / 100)[3] > 200, "{} in {}", FACES[col as usize], COLORS[row as usize]);
            }
        }
    }

    #[test]
    fn a_colour_off_the_list_gets_the_closest_face() {
        assert_eq!(nearest("#3A6EA5"), 3);
        assert_eq!(nearest("#3f70a0"), 3);
        assert_eq!(nearest("blue"), 0);
    }
}
