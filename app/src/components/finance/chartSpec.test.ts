import { describe, expect, it } from "vitest";
import { formatValue, parseChartSpec } from "./chartSpec";

const rows = [
  { category: "Rent", amount: 1450 },
  { category: "Groceries", amount: 420 },
];

describe("parseChartSpec", () => {
  it("reads a bar chart", () => {
    const s = parseChartSpec(JSON.stringify({ type: "bar", title: " Spending ", x: "category", series: ["amount"], unit: "$", data: rows }));
    expect(s).toEqual({ type: "bar", title: "Spending", x: "category", series: ["amount"], unit: "$", data: rows });
  });

  it("defaults to a line and accepts pie as a donut", () => {
    expect(parseChartSpec(JSON.stringify({ x: "category", series: ["amount"], data: rows }))?.type).toBe("line");
    expect(parseChartSpec(JSON.stringify({ type: "Pie", x: "category", series: ["amount"], data: rows }))?.type).toBe("donut");
  });

  it("is null while the block is still streaming", () => {
    expect(parseChartSpec('{"type": "bar", "x": "category", "series": ["amo')).toBeNull();
    expect(parseChartSpec("")).toBeNull();
  });

  it("is null for JSON it can't draw", () => {
    const bad = [
      { type: "bar", x: "category", series: ["amount"], data: "not a list" },
      { type: "bar", x: "category", series: ["amount"], data: [] },
      { type: "bar", series: ["amount"], data: rows },
      { type: "bar", x: "category", series: [], data: rows },
      { type: "radar", x: "category", series: ["amount"], data: rows },
      { type: "bar", x: "category", series: ["missing"], data: rows },
      { type: "bar", x: "category", series: ["amount"], data: [1, 2] },
      [1, 2, 3],
      null,
    ];
    for (const b of bad) expect(parseChartSpec(JSON.stringify(b)), JSON.stringify(b)).toBeNull();
  });

  it("turns number strings into numbers and labels into strings", () => {
    const s = parseChartSpec(JSON.stringify({ x: "year", series: "sales", data: [{ year: 2024, sales: "1,200" }, { year: 2025, sales: "n/a" }] }));
    expect(s?.series).toEqual(["sales"]);
    expect(s?.data).toEqual([{ year: "2024", sales: 1200 }, { year: "2025", sales: null }]);
  });

  it("keeps at most five series", () => {
    const series = ["a", "b", "c", "d", "e", "f"];
    const s = parseChartSpec(JSON.stringify({ x: "m", series, data: [{ m: "Jan", a: 1, b: 1, c: 1, d: 1, e: 1, f: 1 }] }));
    expect(s?.series).toEqual(["a", "b", "c", "d", "e"]);
  });

  it("folds a donut's smallest slices into Other and drops empty ones", () => {
    const data = [1, 50, 3, 40, 0, 2, 30].map((v, i) => ({ k: `s${i}`, v }));
    const s = parseChartSpec(JSON.stringify({ type: "donut", x: "k", series: ["v"], data }));
    expect(s?.data).toEqual([{ k: "s1", v: 50 }, { k: "s3", v: 40 }, { k: "s6", v: 30 }, { k: "s2", v: 3 }, { k: "Other", v: 3 }]);
  });
});

describe("formatValue", () => {
  it("puts currency in front and other units after", () => {
    expect(formatValue(1450, "$")).toBe("$1,450");
    expect(formatValue(-12.5, "%")).toBe("−12.5%");
    expect(formatValue(391, "$B")).toBe("$391B");
    expect(formatValue(12, "kWh")).toBe("12 kWh");
    expect(formatValue(3.14159)).toBe("3.14");
  });
});

describe("niceTicks", () => {
  it("steps in round numbers and starts bars at zero", async () => {
    const { niceTicks } = await import("./ChartBlock");
    expect(niceTicks(120, 1450, true)).toEqual([0, 500, 1000, 1500]);
    expect(niceTicks(235, 440, false)).toEqual([200, 250, 300, 350, 400, 450]);
    expect(niceTicks(-30, 80, true)).toEqual([-50, -25, 0, 25, 50, 75, 100]);
  });
});
