/** What a reply writes inside a ```chart block (the agent's instructions describe it). */
export interface ChartSpec {
  type: "line" | "bar" | "area" | "donut";
  title?: string;
  /** The key in each row that holds its label (month, category…). */
  x: string;
  /** The keys to plot, at most MAX_SERIES; a donut uses the first. */
  series: string[];
  /** "$", "%", "$B", "h": a leading currency sign goes in front, the rest after. */
  unit?: string;
  data: Record<string, string | number | null>[];
}

/** Five validated colours (--chart-1..5); more series would have to repeat one. */
export const MAX_SERIES = 5;
const MAX_ROWS = 500;

const TYPES: Record<string, ChartSpec["type"]> = { line: "line", bar: "bar", area: "area", donut: "donut", pie: "donut" };

const num = (v: unknown): number | null => {
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  if (typeof v === "string" && v.trim() !== "") {
    const n = Number(v.replace(/[,$€£%\s]/g, ""));
    return Number.isFinite(n) ? n : null;
  }
  return null;
};

/**
 * The spec for a complete, drawable block, or null: still streaming, not JSON,
 * or JSON that can't be drawn (no rows, no numbers, unknown chart type).
 * Values given as strings ("1,450") become numbers; labels become strings.
 */
export function parseChartSpec(code: string): ChartSpec | null {
  let s: any;
  try {
    s = JSON.parse(code);
  } catch {
    return null;
  }
  if (!s || typeof s !== "object" || typeof s.x !== "string") return null;
  const type = TYPES[String(s.type ?? "line").toLowerCase()];
  const series: unknown = typeof s.series === "string" ? [s.series] : s.series;
  if (!type || !Array.isArray(series) || series.length === 0 || !series.every((k) => typeof k === "string")) return null;
  if (!Array.isArray(s.data) || s.data.length === 0 || s.data.length > MAX_ROWS) return null;
  if (!s.data.every((r: unknown) => r && typeof r === "object" && !Array.isArray(r))) return null;

  const keys = (series as string[]).slice(0, type === "donut" ? 1 : MAX_SERIES);
  let data = (s.data as Record<string, unknown>[]).map((r) => {
    const row: Record<string, string | number | null> = { [s.x]: String(r[s.x] ?? "") };
    for (const k of keys) row[k] = num(r[k]);
    return row;
  });
  // Every series needs at least one number, or there is nothing to draw.
  if (!keys.every((k) => data.some((r) => r[k] !== null))) return null;

  if (type === "donut") {
    const k = keys[0];
    data = data.filter((r) => typeof r[k] === "number" && (r[k] as number) > 0);
    if (data.length === 0) return null;
    // Past five slices the colours run out and slivers can't be read: fold the smallest into "Other".
    if (data.length > MAX_SERIES) {
      const sorted = [...data].sort((a, b) => (b[k] as number) - (a[k] as number));
      const rest = sorted.slice(MAX_SERIES - 1).reduce((t, r) => t + (r[k] as number), 0);
      data = [...sorted.slice(0, MAX_SERIES - 1), { [s.x]: "Other", [k]: rest }];
    }
  }
  const title = typeof s.title === "string" && s.title.trim() ? s.title.trim() : undefined;
  const unit = typeof s.unit === "string" && s.unit.length <= 6 ? s.unit : undefined;
  return { type, title, x: s.x, series: keys, unit, data };
}

/** A value with the spec's unit, in full: "$" and 1450 → "$1,450"; "%" and 12.5 → "12.5%". */
export function formatValue(v: number, unit?: string): string {
  const pre = unit && /^[$€£¥]/.test(unit) ? unit[0] : "";
  const suf = (unit ?? "").slice(pre.length);
  const a = Math.abs(v);
  const n = a.toLocaleString("en-US", { maximumFractionDigits: a < 10 ? 2 : a < 1000 ? 1 : 0 });
  // A word unit gets a space ("12 kWh"); a symbol or one letter doesn't ("12%", "$391B").
  return `${v < 0 ? "−" : ""}${pre}${n}${suf.length > 1 && /^[a-z]/i.test(suf) ? ` ${suf}` : suf}`;
}
