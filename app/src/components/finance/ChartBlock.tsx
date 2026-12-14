import { useState } from "react";
import {
  Area,
  AreaChart,
  Bar,
  BarChart,
  CartesianGrid,
  Cell,
  Line,
  LineChart,
  Pie,
  PieChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { ChartColumn, Table2 } from "lucide-react";
import { IconButton } from "../IconButton";
import { formatValue, type ChartSpec } from "./chartSpec";

// The five series colours from index.css, in their fixed order (never cycled; the spec caps series at five).
const COLORS = [1, 2, 3, 4, 5].map((i) => `rgb(var(--chart-${i}))`);

export const tooltipStyle = {
  backgroundColor: "rgb(var(--paper-raised))",
  border: "1px solid rgb(var(--line))",
  borderRadius: "8px",
  fontSize: "12px",
  color: "rgb(var(--ink))",
} as const;

export const axisProps = {
  tick: { fontSize: 11, fill: "rgb(var(--ink-muted))" },
  stroke: "rgb(var(--line))",
  tickLine: false,
} as const;

/** 1234567890 → "1.23B"; keeps small numbers as they are. */
export function compact(n: number): string {
  const a = Math.abs(n);
  if (a >= 1e12) return `${(n / 1e12).toFixed(2)}T`;
  if (a >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (a >= 1e6) return `${(n / 1e6).toFixed(2)}M`;
  if (a >= 1e4) return `${(n / 1e3).toFixed(1)}K`;
  return Number.isInteger(n) ? n.toLocaleString("en-US") : n.toFixed(2);
}

/** Round-number ticks (1, 2, 2.5 or 5 × 10ⁿ apart) covering lo..hi; bars and areas always include zero. */
export function niceTicks(lo: number, hi: number, zero: boolean): number[] {
  if (zero) { lo = Math.min(0, lo); hi = Math.max(0, hi); }
  if (lo === hi) { hi = lo + 1; if (!zero) lo -= 1; }
  const raw = (hi - lo) / 5;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 2.5, 5, 10].find((m) => m * mag >= raw) ?? 10) * mag;
  const ticks: number[] = [];
  for (let v = Math.floor(lo / step) * step; v < hi + step - 1e-9; v += step) ticks.push(Number(v.toFixed(10)));
  return ticks;
}

/** "netIncome" / "net_income" → "Net income", for legends when the model sends raw keys. */
export function seriesLabel(k: string): string {
  const words = k.replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[_-]+/g, " ").trim().toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

const KIND: Record<ChartSpec["type"], string> = { bar: "Bar chart", line: "Line chart", area: "Area chart", donut: "Donut chart" };

type TipRow = { name?: string | number; value?: unknown; color?: string; payload?: Record<string, unknown> };

/** The hover card: the label, then each series' value in full, in text colours beside its swatch. */
function Tip({ active, payload, label, fmt, total }: { active?: boolean; payload?: TipRow[]; label?: string | number; fmt: (v: number) => string; total?: number }) {
  if (!active || !payload?.length) return null;
  return (
    <div role="tooltip" className="rounded-lg border border-line bg-paper px-2.5 py-1.5 text-[12px] shadow-pop">
      {label !== undefined && label !== "" && <div className="mb-0.5 text-ink-muted">{label}</div>}
      {payload.map((p) => (
        <div key={String(p.name)} className="flex items-center gap-2 text-ink">
          <span aria-hidden className="h-2 w-2 shrink-0 rounded-[2px]" style={{ background: p.color ?? (p.payload?.fill as string) }} />
          <span className="text-ink-muted">{p.name}</span>
          <span className="ml-auto pl-3 font-medium tabular-nums">
            {fmt(Number(p.value))}
            {total ? <span className="ml-1.5 font-normal text-ink-muted">{Math.round((Number(p.value) / total) * 100)}%</span> : null}
          </span>
        </div>
      ))}
    </div>
  );
}

function Swatch({ i }: { i: number }) {
  return <span aria-hidden className="h-2.5 w-2.5 shrink-0 rounded-[3px]" style={{ background: COLORS[i] }} />;
}

/** A ```chart block, drawn in the reply with the theme's chart colours. A table of the same numbers is one click away. */
export function ChartBlock({ spec }: { spec: ChartSpec }) {
  const [asTable, setAsTable] = useState(false);
  const full = (v: number) => formatValue(v, spec.unit);
  // Axis ticks stay short: "$1.5K", "12%".
  const pre = spec.unit && /^[$€£¥]/.test(spec.unit) ? spec.unit[0] : "";
  const tick = (v: number) => `${v < 0 ? "−" : ""}${pre}${compact(Math.abs(Number(v)))}${(spec.unit ?? "").slice(pre.length)}`;
  const names = spec.series.map(seriesLabel);
  const animate = typeof window !== "undefined" && !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  const motion = { isAnimationActive: animate, animationDuration: 420, animationEasing: "ease-out" as const };
  const summary = `${spec.title ? `${spec.title}. ` : ""}${KIND[spec.type]} of ${names.join(", ")} by ${seriesLabel(spec.x).toLowerCase()}, ${spec.data.length} ${spec.data.length === 1 ? "point" : "points"}.`;

  const values = spec.data.flatMap((r) => spec.series.map((k) => r[k])).filter((v): v is number => typeof v === "number");
  const ticks = niceTicks(Math.min(...values), Math.max(...values), spec.type !== "line");

  let plot: JSX.Element;
  if (spec.type === "donut") {
    const k = spec.series[0];
    const total = spec.data.reduce((t, r) => t + (r[k] as number), 0);
    plot = (
      <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
        <div role="img" aria-label={summary} className="relative h-[168px] w-[168px] shrink-0">
          {/* The label above names the chart for screen readers; the table view holds its numbers. */}
          <div aria-hidden className="h-full w-full">
          <ResponsiveContainer width="100%" height="100%">
            <PieChart>
              <Pie data={spec.data} dataKey={k} nameKey={spec.x} innerRadius="62%" outerRadius="100%" stroke="rgb(var(--paper))" strokeWidth={2} startAngle={90} endAngle={-270} {...motion}>
                {spec.data.map((_, i) => <Cell key={i} fill={COLORS[i]} />)}
              </Pie>
              <Tooltip content={<Tip fmt={full} total={total} />} wrapperStyle={{ zIndex: 10 }} />
            </PieChart>
          </ResponsiveContainer>
          </div>
          <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center">
            <span className="text-[15px] font-semibold tabular-nums text-ink">{tick(total)}</span>
            <span className="text-[11px] text-ink-muted">total</span>
          </div>
        </div>
        <ul className="min-w-0 flex-1 space-y-1.5 text-[12.5px]">
          {spec.data.map((r, i) => (
            <li key={i} className="flex items-center gap-2">
              <Swatch i={i} />
              <span className="min-w-0 truncate text-ink" title={String(r[spec.x])}>{r[spec.x]}</span>
              <span className="ml-auto pl-3 tabular-nums text-ink">{full(r[k] as number)}</span>
              <span className="w-9 text-right tabular-nums text-ink-muted">{Math.round(((r[k] as number) / total) * 100)}%</span>
            </li>
          ))}
        </ul>
      </div>
    );
  } else {
    const common = { data: spec.data, margin: { top: 6, right: 6, bottom: 0, left: 0 } };
    const axes = (
      <>
        <CartesianGrid stroke="rgb(var(--line-soft))" vertical={false} />
        <XAxis dataKey={spec.x} {...axisProps} minTickGap={12} tickMargin={6} />
        <YAxis
          {...axisProps}
          axisLine={false}
          width={48}
          tickFormatter={tick}
          // Bars and areas start at zero or their sizes lie; lines can zoom to their range.
          ticks={ticks}
          domain={[ticks[0], ticks[ticks.length - 1]]}
          interval={0}
        />
        <Tooltip
          content={<Tip fmt={full} />}
          cursor={spec.type === "bar" ? { fill: "rgb(var(--ink) / 0.05)" } : { stroke: "rgb(var(--line-strong))" }}
          wrapperStyle={{ zIndex: 10 }}
        />
      </>
    );
    const chart =
      spec.type === "bar" ? (
        <BarChart {...common} barGap={2}>
          {axes}
          {spec.series.map((k, i) => (
            <Bar key={k} dataKey={k} name={names[i]} fill={COLORS[i]} radius={[4, 4, 0, 0]} maxBarSize={40} {...motion} />
          ))}
        </BarChart>
      ) : spec.type === "area" ? (
        <AreaChart {...common}>
          {axes}
          {spec.series.map((k, i) => (
            <Area key={k} dataKey={k} name={names[i]} stroke={COLORS[i]} fill={COLORS[i]} fillOpacity={0.12} strokeWidth={2} type="monotone" connectNulls
              activeDot={{ r: 4, stroke: "rgb(var(--paper))", strokeWidth: 2 }} {...motion} />
          ))}
        </AreaChart>
      ) : (
        <LineChart {...common}>
          {axes}
          {spec.series.map((k, i) => (
            <Line key={k} dataKey={k} name={names[i]} stroke={COLORS[i]} strokeWidth={2} dot={false} type="monotone" connectNulls
              activeDot={{ r: 4, stroke: "rgb(var(--paper))", strokeWidth: 2 }} {...motion} />
          ))}
        </LineChart>
      );
    plot = (
      <>
        {spec.series.length > 1 && (
          <ul className="mb-2 flex flex-wrap gap-x-4 gap-y-1 text-[12px] text-ink-muted">
            {names.map((n, i) => (
              <li key={n} className="flex items-center gap-1.5"><Swatch i={i} />{n}</li>
            ))}
          </ul>
        )}
        <div role="img" aria-label={summary} className="h-[220px]">
          <div aria-hidden className="h-full w-full">
            <ResponsiveContainer width="100%" height="100%">{chart}</ResponsiveContainer>
          </div>
        </div>
      </>
    );
  }

  return (
    <figure data-kind="chart" className="my-3 rounded-xl border border-line px-4 pb-3 pt-2.5">
      <div className="mb-2 flex min-h-7 items-center gap-2">
        <figcaption className="min-w-0 flex-1 text-balance text-[13px] font-medium leading-snug text-ink">{spec.title}</figcaption>
        <IconButton
          size="sm"
          icon={asTable ? <ChartColumn /> : <Table2 />}
          label={asTable ? "Show as chart" : "Show as table"}
          onClick={() => setAsTable((v) => !v)}
          className="-mr-1.5"
        />
      </div>
      {asTable ? (
        <div className="max-h-[260px] overflow-auto">
          <table className="w-full border-collapse text-[12.5px]">
            <thead>
              <tr>
                <th className="border-b border-line py-1 pr-3 text-left font-medium text-ink-muted">{seriesLabel(spec.x)}</th>
                {names.map((n) => <th key={n} className="border-b border-line py-1 pl-3 text-right font-medium text-ink-muted">{n}</th>)}
              </tr>
            </thead>
            <tbody>
              {spec.data.map((r, i) => (
                <tr key={i}>
                  <td className="border-b border-line-soft py-1 pr-3 text-ink">{r[spec.x]}</td>
                  {spec.series.map((k) => (
                    <td key={k} className="border-b border-line-soft py-1 pl-3 text-right tabular-nums text-ink">
                      {typeof r[k] === "number" ? full(r[k] as number) : "–"}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        plot
      )}
    </figure>
  );
}
