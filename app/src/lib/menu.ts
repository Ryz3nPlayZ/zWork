// Shared look and placement for the composer's menus (security, crew, model).

/** A ghost trigger: no border, same height and radius as the icon buttons beside it. */
export const MENU_TRIGGER =
  "press ring-focus inline-flex h-8 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg px-2 text-[12.5px] font-medium text-ink-soft transition-colors hover:bg-ink/5 hover:text-ink disabled:cursor-not-allowed disabled:opacity-40";

/** The menu panel. Items inside use rounded-lg. */
export const MENU_PANEL =
  "absolute z-50 overflow-y-auto overscroll-contain animate-menu-in rounded-xl border border-line bg-paper-raised p-1 shadow-pop";

export type MenuPlacement = { dropDown: boolean; maxHeight: number };

type Span = { top: number; bottom: number };

/**
 * Where a menu opened from a trigger at `r` goes: toward the side with more
 * room, and no taller than that room. The room is the part of the window
 * every clipping ancestor (`clips`) still shows, minus any top bar (`bars`,
 * e.g. the chat title) laid over the top of that box.
 */
export function placeMenu(r: Span, clips: Span[], bars: (Span & { height: number })[], windowHeight: number): MenuPlacement {
  let top = Math.max(0, ...clips.map((c) => c.top));
  const bottom = Math.min(windowHeight, ...clips.map((c) => c.bottom));
  for (const b of bars) {
    if (b.height < 120 && b.top <= top + 1 && b.bottom <= r.top) top = Math.max(top, b.bottom);
  }
  const above = r.top - top;
  const below = bottom - r.bottom;
  const dropDown = below > above;
  // 8px gap to the trigger, 12px to the edge.
  return { dropDown, maxHeight: Math.max(0, (dropDown ? below : above) - 20) };
}

/** `placeMenu` for a trigger element, measured from the page. */
export function menuPlacement(el: Element | null): MenuPlacement {
  if (!el) return { dropDown: false, maxHeight: 400 };
  // The menu is cut off by the boxes that clip it (the page under the window's
  // drag band, the chat pane), not just by the window.
  const clips: DOMRect[] = [];
  for (let a = el.parentElement; a; a = a.parentElement) {
    if (getComputedStyle(a).overflowY !== "visible") clips.push(a.getBoundingClientRect());
  }
  const bars = Array.from(document.querySelectorAll("[data-tauri-drag-region]"), (e) => e.getBoundingClientRect());
  return placeMenu(el.getBoundingClientRect(), clips, bars, window.innerHeight);
}
