import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { MotionConfig, motion } from "framer-motion";
import { GripVertical } from "lucide-react";
import { cn } from "../../lib/cn";
import { OverflowMenu, type MenuItem } from "../page/Page";
import { COLS, GAP, KEY_STEP_H, ROW, arrange, clampH, clampW, defaultWidth, moveTo, rowsFor, span, type Layout } from "./layout";

export interface Block {
  id: string;
  title: string;
  /** Small fact after the title, like a count. */
  meta?: ReactNode;
  /** Buttons in the header, before the menu. */
  actions?: ReactNode;
  menu: MenuItem[];
  /** "ink": the one inverted card that leads the page. */
  tone?: "ink";
  children: ReactNode;
}

/** The block header's height; content is measured below it. */
const HEAD = 40;

/** Columns for a grid this wide: the full 6, a pair, or one stack. */
const colsFor = (px: number) => (px >= 880 ? COLS : px >= 540 ? 2 : 1);

/**
 * Home's blocks on a snapping grid. Drag a header to move a block, drag the
 * corner to resize it, or use the grip button with the arrow keys (Shift to
 * resize). Blocks fit their content until the user sets a height.
 */
export function Dashboard({ blocks, layout, onLayout }: { blocks: Block[]; layout: Layout; onLayout: (l: Layout) => void }) {
  const grid = useRef<HTMLDivElement>(null);
  const [cols, setCols] = useState(COLS);
  const [fit, setFit] = useState<Record<string, number>>({});
  const [dragging, setDragging] = useState<string | null>(null);
  const [said, setSaid] = useState("");
  const refocus = useRef<string | null>(null);

  useLayoutEffect(() => {
    const el = grid.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => setCols(colsFor(e.contentRect.width)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const order = arrange(layout, blocks.map((b) => b.id));
  const byId = new Map(blocks.map((b) => [b.id, b]));
  const width = (id: string) => layout.size[id]?.w ?? defaultWidth(id);
  const rows = (id: string) => layout.size[id]?.h ?? fit[id] ?? 8;

  // React moves a block's node when the order changes, which drops focus; put it back on the grip.
  useEffect(() => {
    const id = refocus.current;
    if (!id) return;
    refocus.current = null;
    grid.current?.querySelector<HTMLElement>(`[data-block="${CSS.escape(id)}"] [data-grip]`)?.focus();
  });

  const move = (id: string, to: number) => onLayout({ ...layout, order: moveTo(order, id, to) });
  const resize = (id: string, w: number, h: number | undefined) =>
    onLayout({ ...layout, order, size: { ...layout.size, [id]: h === undefined ? { w } : { w, h } } });

  // ── Drag to move ──
  const drag = useRef<{ id: string; x: number; y: number; on: boolean; last: string | null } | null>(null);

  function onHeadDown(e: ReactPointerEvent<HTMLDivElement>, id: string) {
    if (e.button !== 0 || (e.target as Element).closest("button:not([data-grip]), a, input, [role=menu]")) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { id, x: e.clientX, y: e.clientY, on: false, last: null };
  }

  function onHeadMove(e: ReactPointerEvent<HTMLDivElement>) {
    const d = drag.current;
    if (!d) return;
    if (!d.on) {
      if (Math.hypot(e.clientX - d.x, e.clientY - d.y) < 5) return;
      d.on = true;
      setDragging(d.id);
    }
    const over = document
      .elementsFromPoint(e.clientX, e.clientY)
      .map((el) => el.closest<HTMLElement>("[data-block]"))
      .find((el) => el && grid.current?.contains(el));
    const target = over?.dataset.block ?? null;
    // Only swap when the pointer reaches a new block, so a block that just slid under it doesn't swap back.
    if (!target || target === d.id) {
      d.last = null;
      return;
    }
    if (target === d.last) return;
    d.last = target;
    move(d.id, order.indexOf(target));
  }

  function onHeadUp() {
    const d = drag.current;
    drag.current = null;
    if (d?.on) {
      setDragging(null);
      const b = byId.get(d.id);
      if (b) setSaid(`${b.title} moved to place ${order.indexOf(d.id) + 1} of ${order.length}.`);
    }
  }

  // ── Drag the corner to resize ──
  function onCornerDown(e: ReactPointerEvent<HTMLDivElement>, id: string) {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const colPx = ((grid.current?.clientWidth ?? 0) + GAP) / cols;
    const start = { x: e.clientX, y: e.clientY, span: span(width(id), cols), h: rows(id) };
    setDragging(id);
    let last = "";
    const onMoveCorner = (ev: PointerEvent) => {
      const s = Math.min(cols, Math.max(1, start.span + Math.round((ev.clientX - start.x) / colPx)));
      const w = cols === 1 ? width(id) : clampW((s * COLS) / cols);
      const h = clampH(start.h + Math.round((ev.clientY - start.y) / (ROW + GAP)));
      if (`${w}x${h}` === last) return;
      last = `${w}x${h}`;
      resize(id, w, h);
    };
    const onUp = () => {
      el.removeEventListener("pointermove", onMoveCorner);
      el.removeEventListener("pointerup", onUp);
      el.removeEventListener("pointercancel", onUp);
      setDragging(null);
    };
    el.addEventListener("pointermove", onMoveCorner);
    el.addEventListener("pointerup", onUp);
    el.addEventListener("pointercancel", onUp);
  }

  // ── Keyboard: arrows move, Shift+arrows resize ──
  function onGripKey(e: KeyboardEvent, id: string) {
    const dir = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[e.key];
    if (!dir) return;
    e.preventDefault();
    const b = byId.get(id)!;
    const i = order.indexOf(id);
    if (!e.shiftKey) {
      const to = Math.max(0, Math.min(order.length - 1, i + dir));
      if (to === i) return setSaid(`${b.title} is already ${dir < 0 ? "first" : "last"}.`);
      refocus.current = id;
      move(id, to);
      setSaid(`${b.title} moved to place ${to + 1} of ${order.length}.`);
      return;
    }
    const horizontal = e.key === "ArrowLeft" || e.key === "ArrowRight";
    const w = horizontal ? clampW(width(id) + dir) : width(id);
    const h = horizontal ? layout.size[id]?.h : clampH(rows(id) + dir * KEY_STEP_H);
    resize(id, w, h);
    setSaid(`${b.title} is ${w} of ${COLS} columns wide${h ? `, ${h} rows tall` : ""}.`);
  }

  return (
    <MotionConfig reducedMotion="user">
      <div
        ref={grid}
        className={cn("grid grid-flow-row-dense", dragging && "select-none [&_iframe]:pointer-events-none")}
        style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`, gridAutoRows: ROW, gap: GAP }}
      >
        {order.map((id) => {
          const b = byId.get(id)!;
          const ink = b.tone === "ink";
          return (
            <motion.section
              key={id}
              layout="position"
              transition={{ type: "tween", duration: 0.32, ease: [0.22, 1, 0.36, 1] }}
              data-block={id}
              aria-label={b.title}
              className={cn(
                "group/block relative flex min-h-0 min-w-0 flex-col rounded-2xl border focus-within:z-10",
                ink ? "border-ink bg-ink text-paper" : "bg-paper-raised",
                dragging === id ? "z-20 shadow-pop" : "",
                !ink && (dragging === id ? "border-line-strong" : "border-line"),
              )}
              style={{ gridColumn: `span ${span(width(id), cols)}`, gridRow: `span ${rows(id)}` }}
            >
              <div
                className={cn(
                  "flex shrink-0 items-center gap-1 pl-3.5 pr-1.5",
                  dragging === id ? "cursor-grabbing" : "cursor-grab",
                  // The header's icon buttons are drawn for paper; on ink they turn paper-coloured.
                  // (Direct children and the menu's trigger only: the open menu itself stays paper.)
                  ink && "[&>button:hover]:bg-paper/10 [&>button:hover]:text-paper [&>button]:text-paper/80 [&>div>button:hover]:bg-paper/10 [&>div>button:hover]:text-paper [&>div>button]:text-paper/80",
                )}
                style={{ height: HEAD }}
                onPointerDown={(e) => onHeadDown(e, id)}
                onPointerMove={onHeadMove}
                onPointerUp={onHeadUp}
                onPointerCancel={onHeadUp}
              >
                <h2 className={cn("min-w-0 truncate text-[12.5px] font-semibold", ink ? "text-paper" : "text-ink")} title={b.title}>
                  {b.title}
                </h2>
                {b.meta !== undefined && <span className={cn("shrink-0 text-[12px] tabular-nums", ink ? "text-paper/80" : "text-ink-soft")}>{b.meta}</span>}
                <div className="flex-1" />
                {b.actions}
                <button
                  type="button"
                  data-grip=""
                  aria-label={`Move or resize ${b.title}`}
                  aria-describedby="home-grip-help"
                  title="Drag to move. Arrow keys move, Shift + arrows resize."
                  onKeyDown={(e) => onGripKey(e, id)}
                  className="press ring-focus inline-flex h-7 w-6 shrink-0 cursor-grab items-center justify-center rounded-md text-ink-muted transition-[color,background-color] duration-[140ms] ease-out hover:bg-state-hover hover:text-ink [&_svg]:h-3.5 [&_svg]:w-3.5"
                >
                  <GripVertical />
                </button>
                <OverflowMenu label={`${b.title} options`} items={b.menu} className="w-44" />
              </div>
              {/* A block that fits its content never scrolls; one past the height cap (or sized by hand) does. */}
              <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain rounded-b-[15px]">
                <Measure onRows={(r) => setFit((f) => (f[id] === r ? f : { ...f, [id]: r }))}>{b.children}</Measure>
              </div>
              <div
                aria-hidden
                onPointerDown={(e) => onCornerDown(e, id)}
                className={cn(
                  "absolute bottom-0 right-0 flex h-5 w-5 cursor-nwse-resize items-end justify-end p-1 opacity-0 transition-opacity duration-150 ease-smooth group-hover/block:opacity-100",
                  ink ? "text-paper/60" : "text-ink-faint",
                )}
              >
                <svg viewBox="0 0 8 8" className="h-2 w-2" fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round">
                  <path d="M7 1 1 7M7 4.5 4.5 7" />
                </svg>
              </div>
            </motion.section>
          );
        })}
      </div>
      <p id="home-grip-help" className="sr-only">
        Arrow keys move this block. Shift and arrow keys change its size.
      </p>
      <p className="sr-only" aria-live="polite">
        {said}
      </p>
    </MotionConfig>
  );
}

/** Reports how many grid rows its content needs. */
function Measure({ onRows, children }: { onRows: (rows: number) => void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const cb = useRef(onRows);
  cb.current = onRows;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    // + 2 for the 1px border top and bottom.
    const ro = new ResizeObserver(() => cb.current(rowsFor(HEAD + el.offsetHeight + 2)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return <div ref={ref}>{children}</div>;
}
