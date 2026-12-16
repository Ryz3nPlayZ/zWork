import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { isCall, parse, resolve, type Value } from "./genuiSpec";
import { WIDGET_LIBRARY } from "./GenUI";

const names = (v: Value): string[] => (Array.isArray(v) ? v.flatMap(names) : isCall(v) ? [v.$call, ...v.args.flatMap(names)] : []);

describe("widget specs", () => {
  it("reads statements in any order and starts at root", () => {
    const root = resolve(parse(`root = Stack([kpi, chart])\nchart = BarChart(["Jan", "Feb"], [Series("Spent", [1, 2.5])])\nkpi = Metric("Spent", "$1,240", "+8%")`));
    expect(names(root)).toEqual(["Stack", "Metric", "BarChart", "Series"]);
    expect(isCall(root) && root.args[0]).toEqual([
      { $call: "Metric", args: ["Spent", "$1,240", "+8%"] },
      { $call: "BarChart", args: [["Jan", "Feb"], [{ $call: "Series", args: ["Spent", [1, 2.5]] }]] },
    ]);
  });

  it("renders a half-streamed program as far as it got", () => {
    const root = resolve(parse(`root = Stack([kpi, list])\nkpi = Metric("Open", 1`));
    expect(root).toEqual({ $call: "Stack", args: [[{ $call: "Metric", args: ["Open", 1] }, null]] });
    expect(resolve(parse('root = Text("Half a sent'))).toEqual({ $call: "Text", args: ["Half a sent"] });
  });

  it("survives fences, comments, cycles and model-written $ keys", () => {
    const text = "Here it is:\n```openui\n// my widget\nroot = Stack([a])\na = Stack([root])\n```";
    expect(resolve(parse(text))).toEqual({ $call: "Stack", args: [[{ $call: "Stack", args: [[null]] }]] });
    // An object the model writes can't pose as a call or a reference.
    const obj = resolve(parse('root = Text({ $call: "X", $ref: "root" })')) as { args: Value[] };
    expect(isCall(obj.args[0])).toBe(false);
  });

  it("is the library the sidecar teaches the model", () => {
    const rust = readFileSync(new URL("../../../../sidecar-rust/src/widgets.rs", import.meta.url), "utf8");
    for (const [name, args] of Object.entries(WIDGET_LIBRARY)) {
      const sig = new RegExp(`${name}\\(${args.map((a, i) => `${a}\\??${i < args.length - 1 ? ", " : ""}`).join("")}\\)`);
      expect(rust, name).toMatch(sig);
    }
  });
});
