/**
 * Windows for quick control: the bar ("pilot") and the ring that shows where
 * to click ("pointer"). The pointer is a small transparent window, always on
 * top and click-through, moved over the element the driver reported.
 *
 * The driver reports a Mac element in points and a Windows or Linux element in
 * screen pixels. So on a Mac the pointer is placed in logical units, elsewhere
 * in physical ones, scaled by the monitor the element is on. Inside the
 * pointer webview everything is CSS pixels again.
 */
import type { PilotFrame } from "./api";
import { isMacOS } from "./platform";

/** Room between the element and the ring, and the label strip, in CSS pixels. */
export const RING_PAD = 8;
export const LABEL_H = 30;
const MIN_W = 180;

export type Rect = { x: number; y: number; w: number; h: number };

export type PointerLayout = {
  /** The pointer window, in the frame's units. */
  win: Rect;
  /** The ring's size inside it, in CSS pixels. */
  ring: { w: number; h: number };
  /** The label sits above the ring when there's no room under it. */
  labelAbove: boolean;
};

/** Where the pointer window goes for `f`, on a screen of `scale` whose usable area is `area` (same units as `f`). */
export function pointerLayout(f: PilotFrame, scale: number, area: Rect | null): PointerLayout {
  const s = scale > 0 ? scale : 1;
  const pad = RING_PAD * s;
  const label = LABEL_H * s;
  const w = Math.max(f.w + pad * 2, MIN_W * s);
  const h = f.h + pad * 2 + label;
  let x = f.x + f.w / 2 - w / 2;
  if (area) x = Math.min(Math.max(x, area.x), area.x + area.w - w);
  const labelAbove = !!area && f.y + f.h + pad + label > area.y + area.h;
  const y = labelAbove ? f.y - pad - label : f.y - pad;
  return {
    win: { x, y, w, h },
    ring: { w: f.w / s + RING_PAD * 2, h: f.h / s + RING_PAD * 2 },
    labelAbove,
  };
}

export type PointerMessage = { label: string; ring: { w: number; h: number }; labelAbove: boolean; asking: boolean };

/** The monitor holding the frame's centre: its scale and work area in the frame's units. */
async function screenFor(f: PilotFrame, mac: boolean): Promise<{ scale: number; area: Rect | null }> {
  try {
    const { availableMonitors } = await import("@tauri-apps/api/window");
    const cx = f.x + f.w / 2;
    const cy = f.y + f.h / 2;
    for (const m of await availableMonitors()) {
      const k = m.scaleFactor || 1;
      const a = m.workArea ?? { position: m.position, size: m.size };
      // Mac frames are points, so compare against the monitor in points.
      const d = mac ? k : 1;
      const area = { x: a.position.x / d, y: a.position.y / d, w: a.size.width / d, h: a.size.height / d };
      const full = { x: m.position.x / d, y: m.position.y / d, w: m.size.width / d, h: m.size.height / d };
      if (cx >= full.x && cx < full.x + full.w && cy >= full.y && cy < full.y + full.h) {
        return { scale: mac ? 1 : k, area };
      }
    }
  } catch {
    /* not in the desktop app */
  }
  return { scale: mac ? 1 : window.devicePixelRatio || 1, area: null };
}

/** Rings the element at `f` with `label` under it. Never clicks: the window ignores the mouse. */
export async function showPointer(f: PilotFrame, label: string, asking = false) {
  try {
    const mac = isMacOS();
    const { scale, area } = await screenFor(f, mac);
    const lay = pointerLayout(f, scale, area);
    const [{ WebviewWindow }, dpi, { emitTo }] = await Promise.all([
      import("@tauri-apps/api/webviewWindow"),
      import("@tauri-apps/api/dpi"),
      import("@tauri-apps/api/event"),
    ]);
    const w = await WebviewWindow.getByLabel("pointer");
    if (!w) return;
    const r = lay.win;
    const pos = mac ? new dpi.LogicalPosition(r.x, r.y) : new dpi.PhysicalPosition(Math.round(r.x), Math.round(r.y));
    const size = mac ? new dpi.LogicalSize(r.w, r.h) : new dpi.PhysicalSize(Math.round(r.w), Math.round(r.h));
    await Promise.all([w.setPosition(pos), w.setSize(size)]);
    const msg: PointerMessage = { label, ring: lay.ring, labelAbove: lay.labelAbove, asking };
    await emitTo("pointer", "pilot:point", msg);
    await w.show();
    // After show, never before: on Linux this ends the app for a window that was never shown.
    await w.setIgnoreCursorEvents(true).catch(() => {});
  } catch {
    /* not in the desktop app, or the window is gone: the bar still says it in words */
  }
}

export async function hidePointer() {
  try {
    const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
    await (await WebviewWindow.getByLabel("pointer"))?.hide();
  } catch {
    /* not in the desktop app */
  }
}
