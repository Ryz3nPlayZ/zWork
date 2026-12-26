//! Home's blocks on a snapping grid, after the React `Dashboard.tsx` and `layout.ts`:
//! 6 columns (2 in a narrower window, 1 in a narrow one), rows of 8px with 12px
//! gaps, each block as tall as its content, packed like CSS `grid-auto-flow: row dense`.
//! Drag a header to move a block, drag the corner to resize it, or focus the grip
//! and use the arrow keys (Shift to resize). The layout is kept in preferences.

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
/// Shift+Up/Down changes a block's height by this many rows (React's `KEY_STEP_H`).
const KEY_STEP_H: usize = 3;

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
pub(crate) fn block_width(id: &str, width: f32, saved: &crate::prefs::Prefs) -> f32 {
    let cols = cols_for(width);
    let cs = span(saved.home_size.get(id).map_or_else(|| default_width(id), |s| s.w), cols);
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
    /// The block being moved or resized, while the pointer holds it.
    static HELD: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The block the pointer last swapped with, so one that just slid under it doesn't swap back.
    static LAST_OVER: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Where the pointer pressed a corner, so a resize follows the change since then.
    static SIZE_FROM: RefCell<Point<Pixels>> = RefCell::new(Point::default());
    /// The blocks on Home in the last paint, for the grip's arrow keys.
    static HOME_IDS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// What a header drag carries.
#[derive(Clone)]
struct Moving(String);

/// What a corner drag carries: the block, its width in columns of 6 (kept in a one-column grid),
/// and the columns and rows it spanned when pressed.
#[derive(Clone)]
struct Sizing {
    id: String,
    w: usize,
    span: usize,
    rows: usize,
}

/// Nothing follows the pointer: the block itself moves in the grid.
struct NoGhost;

impl Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Saved order first (what's still on Home), then any new blocks in their usual place.
fn arrange(saved: &[String], available: &[String]) -> Vec<String> {
    let mut out: Vec<String> = saved.iter().filter(|id| available.contains(id)).cloned().collect();
    for id in available {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

/// `order` with `id` taken out and put back at place `to`.
fn move_to(order: &[String], id: &str, to: usize) -> Vec<String> {
    let mut out: Vec<String> = order.iter().filter(|x| *x != id).cloned().collect();
    out.insert(to.min(out.len()), id.to_string());
    out
}

fn clamp_w(w: usize) -> usize {
    w.clamp(1, COLS)
}

fn clamp_h(h: usize) -> usize {
    h.clamp(MIN_H, MAX_H)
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
    fn home_width(&self, id: &str) -> usize {
        self.prefs.home_size.get(id).map_or_else(|| default_width(id), |s| clamp_w(s.w))
    }

    fn home_move(&mut self, order: &[String], id: &str, to: usize, cx: &mut Context<Self>) {
        let next = move_to(order, id, to);
        if next != order {
            self.prefs.home_order = next;
            self.prefs.save(&self.prefs_path);
            cx.notify();
        }
    }

    fn home_resize(&mut self, id: &str, w: usize, h: Option<usize>, cx: &mut Context<Self>) {
        let size = crate::prefs::HomeSize { w, h };
        if self.prefs.home_size.get(id) != Some(&size) {
            self.prefs.home_size.insert(id.to_string(), size);
            self.prefs.save(&self.prefs_path);
            cx.notify();
        }
    }

    /// `width` is the room the grid has.
    pub(crate) fn dashboard(&self, blocks: Vec<Block>, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let cols = cols_for(width);
        let col_w = (width - GAP * (cols - 1) as f32) / cols as f32;
        let ids: Vec<String> = blocks.iter().map(|b| b.id.clone()).collect();
        HOME_IDS.with(|h| *h.borrow_mut() = ids.clone());
        let order = arrange(&self.prefs.home_order, &ids);
        let mut blocks = blocks;
        blocks.sort_by_key(|b| order.iter().position(|id| *id == b.id).unwrap_or(usize::MAX));
        if !cx.has_active_drag() {
            HELD.with(|h| *h.borrow_mut() = None);
        }
        let held = HELD.with(|h| h.borrow().clone());
        let sizes: Vec<(usize, usize)> = blocks
            .iter()
            .map(|b| {
                let set = self.prefs.home_size.get(&b.id).and_then(|s| s.h).map(clamp_h);
                let h = HEIGHTS.with(|m| m.borrow().get(&b.id).copied());
                // + 2 for the border; 8 rows until the first paint has measured it.
                (span(self.home_width(&b.id), cols), set.unwrap_or_else(|| h.map_or(8, |h| rows_for(HEAD + h + 2.))))
            })
            .collect();
        let (spots, rows) = pack(&sizes, cols);
        let tall = |n: usize| (n as f32 * (ROW + GAP) - GAP).max(0.);
        // Where each block sits, to find the one under the pointer while moving.
        let rects: Vec<(String, Bounds<Pixels>)> = blocks
            .iter()
            .zip(&sizes)
            .zip(&spots)
            .map(|((b, (cs, rs)), (r, c))| {
                let origin = point(px(*c as f32 * (col_w + GAP)), px(*r as f32 * (ROW + GAP)));
                (b.id.clone(), Bounds { origin, size: size(px(*cs as f32 * col_w + (*cs - 1) as f32 * GAP), px(tall(*rs))) })
            })
            .collect();
        let moving_order = order.clone();
        let mut grid = div()
            .id("home_grid")
            .relative()
            .w(px(width))
            .h(px(tall(rows)))
            .on_drag_move::<Moving>(cx.listener(move |this, ev: &DragMoveEvent<Moving>, _w, cx| {
                let id = ev.drag(cx).0.clone();
                let at = ev.event.position - ev.bounds.origin;
                let over = rects.iter().find(|(_, r)| r.contains(&at)).map(|(id, _)| id.clone());
                match over.filter(|o| *o != id) {
                    None => LAST_OVER.with(|l| *l.borrow_mut() = None),
                    Some(target) => {
                        if LAST_OVER.with(|l| l.borrow().as_deref() == Some(target.as_str())) {
                            return;
                        }
                        LAST_OVER.with(|l| *l.borrow_mut() = Some(target.clone()));
                        let to = moving_order.iter().position(|x| *x == target).unwrap_or(0);
                        this.home_move(&moving_order, &id, to, cx);
                    }
                }
            }))
            .on_drag_move::<Sizing>(cx.listener(move |this, ev: &DragMoveEvent<Sizing>, _w, cx| {
                // The size follows the pointer's change since the press, so a block that jumps
                // to another row as it grows doesn't snap under the pointer.
                let d = ev.drag(cx).clone();
                let moved = ev.event.position - SIZE_FROM.with(|f| *f.borrow());
                let steps = |by: Pixels, step: f32| (by.as_f32() / step).round() as i64;
                let span_now = (d.span as i64 + steps(moved.x, col_w + GAP)).clamp(1, cols as i64) as usize;
                let w = if cols == 1 { d.w } else { clamp_w(((span_now * COLS) as f32 / cols as f32).round() as usize) };
                let h = clamp_h((d.rows as i64 + steps(moved.y, ROW + GAP)).max(1) as usize);
                this.home_resize(&d.id, w, Some(h), cx);
            }));
        // The held block paints last, so its shadow lies over its neighbours.
        let mut placed: Vec<_> = blocks.into_iter().zip(sizes).zip(spots).collect();
        placed.sort_by_key(|((b, _), _)| held.as_deref() == Some(b.id.as_str()));
        for ((b, (cs, rs)), (r, c)) in placed {
            let lifted = held.as_deref() == Some(b.id.as_str());
            // Blocks glide to a new place over 320ms (React's layout="position" tween). The cell is
            // what glides, so resizing the window moves them with it instead of trailing behind.
            let (left, top) = window.with_id(SharedString::from(format!("home.pos.{}", b.id)), |window| {
                let glide = crate::ui::motion::smooth(std::time::Duration::from_millis(320));
                let col: f32 = crate::ui::motion::tween_value("col", c as f32, glide.clone(), window, cx);
                let row: f32 = crate::ui::motion::tween_value("row", r as f32, glide, window, cx);
                (col * (col_w + GAP), row * (ROW + GAP))
            });
            grid = grid.child(
                self.block(b, cs, rs, lifted, window, cx)
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(cs as f32 * col_w + (cs - 1) as f32 * GAP))
                    .h(px(tall(rs))),
            );
        }
        grid.into_any_element()
    }

    /// One block: a header to drag (with a grip for the keyboard), its menu, the content, and a
    /// corner to resize it on hover. `lifted` while the pointer holds it.
    fn block(&self, b: Block, span: usize, rows: usize, lifted: bool, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        // The header's icon buttons are drawn for paper; on ink they turn paper-coloured.
        let mut hp = p;
        if b.ink {
            hp.ink = p.paper;
            hp.ink_muted = alpha(p.paper, 0.8);
            hp.overlay_hover = alpha(p.paper, 0.1);
        }
        let id = b.id.clone();
        let group = SharedString::from(format!("home_block_group_{id}"));
        let w = self.home_width(&id);
        let (grip_id, title) = (id.clone(), b.title.to_string());
        let ring = page::focus_ring(&p);
        // Arrows move the block a place; Shift+arrows make it wider, narrower, taller or shorter.
        let grip = div()
            .id(SharedString::from(format!("home_grip_{id}")))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w(px(24.))
            .h(px(28.))
            .rounded(px(6.))
            .hover(move |s| s.bg(hp.overlay_hover))
            .tab_index(0)
            .role(Role::Button)
            .aria_label(SharedString::from(format!("Move or resize {title}")))
            .cursor_grab()
            .focus_visible(move |s| s.shadow(ring))
            .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new("Drag to move. Arrow keys move, Shift + arrows resize.").build(window, cx))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _w, cx| {
                let dir: i64 = match ev.keystroke.key.as_str() {
                    "left" | "up" => -1,
                    "right" | "down" => 1,
                    _ => return,
                };
                cx.stop_propagation();
                if !ev.keystroke.modifiers.shift {
                    let order = arrange(&this.prefs.home_order, &HOME_IDS.with(|h| h.borrow().clone()));
                    let i = order.iter().position(|x| *x == grip_id).unwrap_or(0) as i64;
                    let to = (i + dir).clamp(0, order.len() as i64 - 1) as usize;
                    this.home_move(&order, &grip_id, to, cx);
                    return;
                }
                let horizontal = matches!(ev.keystroke.key.as_str(), "left" | "right");
                let now_w = this.home_width(&grip_id);
                let now_h = this.prefs.home_size.get(&grip_id).and_then(|s| s.h);
                let (w, h) = if horizontal {
                    (clamp_w((now_w as i64 + dir).max(1) as usize), now_h)
                } else {
                    (now_w, Some(clamp_h((now_h.unwrap_or(rows) as i64 + dir * KEY_STEP_H as i64).max(1) as usize)))
                };
                this.home_resize(&grip_id, w, h, cx);
            }))
            .child(widgets::icon(IconName::GripVertical, hp.ink_muted, 14.));
        let held = id.clone();
        let head = div()
            .id(SharedString::from(format!("home_head_{id}")))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(HEAD))
            .pl(px(14.))
            .pr(px(6.))
            .cursor(if lifted { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .on_drag(Moving(id.clone()), move |_, _, _, cx| {
                HELD.with(|h| *h.borrow_mut() = Some(held.clone()));
                LAST_OVER.with(|l| *l.borrow_mut() = None);
                cx.new(|_| NoGhost)
            })
            .child(div().min_w(px(0.)).truncate().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(hp.ink).child(b.title.clone()))
            .when_some(b.meta, |d, meta| {
                d.child(div().flex_none().text_size(px(12.)).text_color(if b.ink { hp.ink_muted } else { p.ink_soft }).child(meta))
            })
            .child(div().flex_1())
            .child(div().flex().items_center().gap(px(4.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(b.actions))
            .child(grip)
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(page::row_menu(format!("home_menu_{}", b.id), format!("{} options", b.title), b.menu, &hp, window, cx)),
            );
        let sized = id.clone();
        let corner = div()
            .id(SharedString::from(format!("home_corner_{id}")))
            .absolute()
            .right(px(0.))
            .bottom(px(0.))
            .size(px(20.))
            .flex()
            .items_end()
            .justify_end()
            .p(px(4.))
            .cursor(CursorStyle::ResizeUpLeftDownRight)
            .opacity(page::row_reveal(group.clone(), window, cx))
            .on_drag(Sizing { id: id.clone(), w, span, rows }, move |_, _, window, cx| {
                HELD.with(|h| *h.borrow_mut() = Some(sized.clone()));
                SIZE_FROM.with(|f| *f.borrow_mut() = window.mouse_position());
                cx.new(|_| NoGhost)
            })
            .child(corner_marks(if b.ink { alpha(p.paper, 0.6) } else { p.ink_faint }));
        div()
            .id(SharedString::from(format!("home_card_{id}")))
            .on_hover(page::row_feel(group.clone(), window, cx).on_hover())
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(if b.ink { p.ink } else if lifted { p.line_strong } else { p.line })
            .bg(if b.ink { p.ink } else { p.paper_raised })
            .text_color(if b.ink { p.paper } else { p.ink })
            .when(lifted, |d| d.shadow_lg())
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
            .child(corner)
    }
}

/// The resize corner's two short diagonal strokes, 8px square.
fn corner_marks(color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
            let mut b = PathBuilder::stroke(px(1.25));
            b.move_to(at(7., 1.));
            b.line_to(at(1., 7.));
            b.move_to(at(7., 4.5));
            b.line_to(at(4.5, 7.));
            if let Ok(path) = b.build() {
                window.paint_path(path, solid_background(Hsla::from(color)));
            }
        },
    )
    .flex_none()
    .size(px(8.))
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
    fn a_saved_order_holds_and_new_blocks_join_at_the_end() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(arrange(&ids(&["week", "today", "gone"]), &ids(&["today", "pulse", "week"])), ids(&["week", "today", "pulse"]));
        assert_eq!(move_to(&ids(&["a", "b", "c"]), "a", 2), ids(&["b", "c", "a"]));
        assert_eq!(move_to(&ids(&["a", "b", "c"]), "c", 0), ids(&["c", "a", "b"]));
    }

    #[test]
    fn widths_follow_the_window() {
        assert_eq!((cols_for(1132.), cols_for(874.), cols_for(500.)), (6, 2, 1));
        assert_eq!((span(4, 2), span(3, 2), span(6, 2), span(2, 1)), (1, 1, 2, 1));
        assert_eq!((rows_for(40.), rows_for(250.), rows_for(5000.)), (5, 14, 45));
    }
}
