//! Home's blocks on a snapping grid, after the React `Dashboard.tsx` and `layout.ts`:
//! 6 columns (2 in a narrower window, 1 in a narrow one), rows of 8px with 12px
//! gaps, each block as tall as its content, packed like CSS `grid-auto-flow: row dense`.
//!
//! shortcut: blocks keep the main app's default widths and can't be dragged or
//! resized yet; upgrade when Home gets its drag handles.

use std::cell::RefCell;

use super::*;
use crate::ui::page::MenuItem;

const COLS: usize = 6;
const ROW: f32 = 8.;
const GAP: f32 = 12.;
/// Height limits in rows: about 90px to 890px.
const MIN_H: usize = 5;
const MAX_H: usize = 45;
/// The block header; content is measured below it.
const HEAD: f32 = 40.;

pub(crate) struct Block {
    pub id: String,
    pub title: SharedString,
    /// A small fact after the title, like a count.
    pub meta: Option<String>,
    /// Buttons in the header, before the menu.
    pub actions: Vec<AnyElement>,
    pub menu: Vec<MenuItem>,
    /// The one inverted card that leads the page.
    pub ink: bool,
    pub body: AnyElement,
}

/// Width in columns (of 6) of a block nobody has sized.
fn default_width(id: &str) -> usize {
    match id {
        "week" => 6,
        // The lead card and the starter sit beside a 2-wide tile, filling the row.
        "today" | "starter" => 4,
        "meetings" | "overnight" | "waiting" => 3,
        _ => 2,
    }
}

/// How wide a block that nobody has sized is, in a grid `width` across.
pub(crate) fn block_width(id: &str, width: f32) -> f32 {
    let cols = cols_for(width);
    let cs = span(default_width(id), cols);
    let col_w = (width - GAP * (cols - 1) as f32) / cols as f32;
    cs as f32 * col_w + (cs - 1) as f32 * GAP
}

/// Columns a block of width `w` spans when the grid has `cols` columns.
fn span(w: usize, cols: usize) -> usize {
    ((w * cols) as f32 / COLS as f32).round().clamp(1., cols as f32) as usize
}

/// Rows needed to show `px` without scrolling.
fn rows_for(px: f32) -> usize {
    (((px + GAP) / (ROW + GAP)).ceil() as usize).clamp(MIN_H, MAX_H)
}

/// The full 6 columns, a pair, or one stack.
fn cols_for(width: f32) -> usize {
    if width >= 880. {
        COLS
    } else if width >= 540. {
        2
    } else {
        1
    }
}

/// Where each block of (columns, rows) goes, and how many rows the grid takes:
/// each block in the first place it fits, looking from the top every time.
fn pack(sizes: &[(usize, usize)], cols: usize) -> (Vec<(usize, usize)>, usize) {
    let mut taken: Vec<Vec<bool>> = Vec::new();
    let mut spots = Vec::with_capacity(sizes.len());
    for &(span, rows) in sizes {
        let span = span.clamp(1, cols);
        let free = |taken: &Vec<Vec<bool>>, r: usize, c: usize| (r..r + rows).all(|y| taken.get(y).is_none_or(|row| row[c..c + span].iter().all(|t| !t)));
        let spot = (0..).find_map(|r| (0..=cols - span).find(|&c| free(&taken, r, c)).map(|c| (r, c))).unwrap_or_default();
        if taken.len() < spot.0 + rows {
            taken.resize(spot.0 + rows, vec![false; cols]);
        }
        for row in &mut taken[spot.0..spot.0 + rows] {
            row[spot.1..spot.1 + span].fill(true);
        }
        spots.push(spot);
    }
    (spots, taken.len())
}

thread_local! {
    /// Each block's content height from the last paint.
    static HEIGHTS: RefCell<HashMap<String, f32>> = RefCell::new(HashMap::new());
}

/// Reports the height of what it wraps after each paint, and draws again when it changed.
fn measured(id: String, content: AnyElement) -> Div {
    div().relative().w_full().child(content).child(
        canvas(
            move |bounds, window, _| {
                let h = bounds.size.height.as_f32();
                let changed = HEIGHTS.with(|m| m.borrow_mut().insert(id.clone(), h).is_none_or(|old| (old - h).abs() > 0.5));
                // Too late to draw again in this frame, so in the next one.
                if changed {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full(),
    )
}

impl Root {
    /// `width` is the room the grid has.
    pub(crate) fn dashboard(&self, blocks: Vec<Block>, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let cols = cols_for(width);
        let col_w = (width - GAP * (cols - 1) as f32) / cols as f32;
        let sizes: Vec<(usize, usize)> = blocks
            .iter()
            .map(|b| {
                let h = HEIGHTS.with(|m| m.borrow().get(&b.id).copied());
                // + 2 for the border; 8 rows until the first paint has measured it.
                (span(default_width(&b.id), cols), h.map_or(8, |h| rows_for(HEAD + h + 2.)))
            })
            .collect();
        let (spots, rows) = pack(&sizes, cols);
        let tall = |n: usize| (n as f32 * (ROW + GAP) - GAP).max(0.);
        let mut grid = div().relative().w(px(width)).h(px(tall(rows)));
        for ((b, (cs, rs)), (r, c)) in blocks.into_iter().zip(sizes).zip(spots) {
            grid = grid.child(
                self.block(b, window, cx)
                    .absolute()
                    .left(px(c as f32 * (col_w + GAP)))
                    .top(px(r as f32 * (ROW + GAP)))
                    .w(px(cs as f32 * col_w + (cs - 1) as f32 * GAP))
                    .h(px(tall(rs))),
            );
        }
        grid.into_any_element()
    }

    fn block(&self, b: Block, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        // The header's icon buttons are drawn for paper; on ink they turn paper-coloured.
        let mut hp = p;
        if b.ink {
            hp.ink = p.paper;
            hp.ink_muted = alpha(p.paper, 0.8);
            hp.overlay_hover = alpha(p.paper, 0.1);
        }
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(HEAD))
            .pl(px(14.))
            .pr(px(6.))
            .child(div().min_w(px(0.)).truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(hp.ink).child(b.title.clone()))
            .when_some(b.meta, |d, meta| {
                d.child(div().flex_none().text_size(px(12.)).text_color(if b.ink { hp.ink_muted } else { p.ink_soft }).child(meta))
            })
            .child(div().flex_1())
            .children(b.actions)
            .child(page::row_menu(format!("home_menu_{}", b.id), format!("{} options", b.title), b.menu, &hp, window, cx));
        div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(if b.ink { p.ink } else { p.line })
            .bg(if b.ink { p.ink } else { p.paper_raised })
            .text_color(if b.ink { p.paper } else { p.ink })
            .child(head)
            .child(
                div()
                    .id(SharedString::from(format!("home_block_{}", b.id)))
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .rounded_b(px(15.))
                    .child(measured(b.id, b.body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn blocks_fill_the_row_then_tuck_under_the_shorter_one() {
        // Today (4 wide, tall) beside a 2-wide tile; the next 2-wide tile goes under the short one.
        let (at, rows) = pack(&[(4, 12), (2, 6), (2, 5)], 6);
        assert_eq!(at, vec![(0, 0), (0, 4), (6, 4)]);
        assert_eq!(rows, 12);
        // A full-width block waits for the row below everything.
        let (at, _) = pack(&[(1, 10), (1, 4), (2, 6)], 2);
        assert_eq!(at, vec![(0, 0), (0, 1), (10, 0)]);
    }

    #[test]
    fn widths_follow_the_window() {
        assert_eq!((cols_for(1132.), cols_for(874.), cols_for(500.)), (6, 2, 1));
        assert_eq!((span(4, 2), span(3, 2), span(6, 2), span(2, 1)), (1, 1, 2, 1));
        assert_eq!((rows_for(40.), rows_for(250.), rows_for(5000.)), (5, 14, 45));
    }
}
