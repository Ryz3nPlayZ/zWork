import { describe, expect, it } from "vitest";
import { arrange, moveTo, rowsFor, span, GAP, ROW, MAX_H, MIN_H } from "./layout";

describe("home layout", () => {
  it("keeps the saved order, adds new blocks after it, drops hidden and gone ones", () => {
    const l = { order: ["week", "gone", "meetings"], size: {}, hidden: ["overnight"] };
    expect(arrange(l, ["meetings", "overnight", "week", "widget:a"])).toEqual(["week", "meetings", "widget:a"]);
  });

  it("scales widths to the columns there are", () => {
    expect(span(6, 6)).toBe(6);
    expect(span(3, 2)).toBe(1);
    expect(span(6, 2)).toBe(2);
    expect(span(2, 1)).toBe(1);
    expect(span(1, 2)).toBe(1);
  });

  it("gives content enough rows, within limits", () => {
    const fits = (px: number) => rowsFor(px) * ROW + (rowsFor(px) - 1) * GAP >= px;
    for (const px of [100, 144, 145, 300, 611]) expect(fits(px)).toBe(true);
    expect(rowsFor(1)).toBe(MIN_H);
    expect(rowsFor(99999)).toBe(MAX_H);
  });

  it("moves a block to a place, clamped to the ends", () => {
    expect(moveTo(["a", "b", "c"], "a", 2)).toEqual(["b", "c", "a"]);
    expect(moveTo(["a", "b", "c"], "c", 0)).toEqual(["c", "a", "b"]);
    expect(moveTo(["a", "b", "c"], "b", 9)).toEqual(["a", "c", "b"]);
  });
});
