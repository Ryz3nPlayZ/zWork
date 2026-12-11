import { describe, expect, it } from "vitest";
import { parseDelimited } from "./delimited";

describe("parseDelimited", () => {
  it("reads quoted cells with commas, quotes and line breaks", () => {
    expect(parseDelimited('Item,Note\r\n"Desk, oak","say ""hi""\nthere"\nLamp,\n', ",")).toEqual([
      ["Item", "Note"],
      ["Desk, oak", 'say "hi"\nthere'],
      ["Lamp", ""],
    ]);
  });
  it("splits tabs and stops at the row limit", () => {
    expect(parseDelimited("a\tb\nc\td\ne\tf", "\t", 2)).toEqual([["a", "b"], ["c", "d"]]);
  });
});
