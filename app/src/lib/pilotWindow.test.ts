import { describe, expect, it } from "vitest";
import { LABEL_H, RING_PAD, pointerLayout } from "./pilotWindow";

describe("pointerLayout", () => {
  it("rings the element with the label under it, in points on a Mac", () => {
    const lay = pointerLayout({ x: 400, y: 300, w: 100, h: 24 }, 1, { x: 0, y: 25, w: 1440, h: 850 });
    expect(lay.labelAbove).toBe(false);
    expect(lay.win.y).toBe(300 - RING_PAD);
    expect(lay.win.h).toBe(24 + RING_PAD * 2 + LABEL_H);
    expect(lay.ring).toEqual({ w: 100 + RING_PAD * 2, h: 24 + RING_PAD * 2 });
    // Narrow elements still get room for a readable label, centred on the element.
    expect(lay.win.w).toBe(180);
    expect(lay.win.x + lay.win.w / 2).toBe(450);
  });

  it("scales by the monitor on Windows and Linux, and keeps the ring size in CSS pixels", () => {
    const lay = pointerLayout({ x: 1000, y: 600, w: 400, h: 60 }, 2, null);
    expect(lay.win.w).toBe(400 + RING_PAD * 4);
    expect(lay.win.h).toBe(60 + RING_PAD * 4 + LABEL_H * 2);
    expect(lay.ring).toEqual({ w: 200 + RING_PAD * 2, h: 30 + RING_PAD * 2 });
  });

  it("stays on screen at the edges: slides in from the side, flips the label above at the bottom", () => {
    const area = { x: 0, y: 0, w: 1920, h: 1040 };
    const left = pointerLayout({ x: 2, y: 100, w: 20, h: 20 }, 1, area);
    expect(left.win.x).toBe(0);
    const right = pointerLayout({ x: 1910, y: 100, w: 10, h: 20 }, 1, area);
    expect(right.win.x + right.win.w).toBe(1920);
    const bottom = pointerLayout({ x: 800, y: 1020, w: 60, h: 18 }, 1, area);
    expect(bottom.labelAbove).toBe(true);
    expect(bottom.win.y).toBe(1020 - RING_PAD - LABEL_H);
  });
});
