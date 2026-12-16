// Where each block sits on Home, and how big it is. Kept on this computer
// (localStorage), so the arrangement survives restarts and new chats.

/** The full grid is this many columns wide; narrower windows scale widths down. */
export const COLS = 6;
/**
 * One grid row, and the gap between rows and columns, in px. Rows are short
 * (one row plus a gap is 20px) so a block that fits its content ends close to
 * where the content does.
 */
export const ROW = 8;
export const GAP = 12;
/** Height limits in rows: about 90px to 890px. */
export const MIN_H = 5;
export const MAX_H = 45;
/** Rows one Shift+arrow press adds or takes away (60px). */
export const KEY_STEP_H = 3;

export interface Layout {
  /** Block ids in reading order. */
  order: string[];
  /** Width in columns (of 6) and, once the user sized it, height in rows. No height = fit what it holds. */
  size: Record<string, { w: number; h?: number }>;
  /** Built-in blocks the user took off Home. */
  hidden: string[];
}

const KEY = "zwork.home.layout.v1";

/** Default width of a block nobody has sized yet. */
export function defaultWidth(id: string): number {
  if (id === "week") return 6;
  // The lead card and the starter sit beside a 2-wide tile, filling the row.
  if (id === "today" || id === "starter") return 4;
  if (id === "meetings" || id === "overnight" || id === "waiting") return 3;
  return 2; // the stat tiles and widgets: three to a row
}

export function loadLayout(): Layout {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || "null");
    if (v && Array.isArray(v.order) && v.size && typeof v.size === "object" && Array.isArray(v.hidden)) return v;
  } catch {}
  return { order: [], size: {}, hidden: [] };
}

export function saveLayout(l: Layout) {
  try {
    localStorage.setItem(KEY, JSON.stringify(l));
  } catch {}
}

/**
 * The blocks to show, in order: saved ones first, then blocks that are new
 * (a widget just made in chat) in the order they're offered. Hidden and gone
 * blocks drop out.
 */
export function arrange(l: Layout, available: string[]): string[] {
  const live = new Set(available.filter((id) => !l.hidden.includes(id)));
  const saved = l.order.filter((id) => live.has(id));
  return [...saved, ...[...live].filter((id) => !saved.includes(id))];
}

/** Columns a block spans when the grid has `cols` columns. */
export function span(w: number, cols: number): number {
  return Math.min(cols, Math.max(1, Math.round((w * cols) / COLS)));
}

/** Rows needed to show `px` of content without scrolling. */
export function rowsFor(px: number): number {
  return clampH(Math.ceil((px + GAP) / (ROW + GAP)));
}

export const clampH = (h: number) => Math.min(MAX_H, Math.max(MIN_H, Math.round(h)));
export const clampW = (w: number) => Math.min(COLS, Math.max(1, Math.round(w)));

/** `order` with `id` moved to `to` (clamped). */
export function moveTo(order: string[], id: string, to: number): string[] {
  const rest = order.filter((x) => x !== id);
  const i = Math.max(0, Math.min(rest.length, to));
  return [...rest.slice(0, i), id, ...rest.slice(i)];
}
