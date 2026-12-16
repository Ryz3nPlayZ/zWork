// zWork's widget library: the components a widget spec (genuiSpec.ts) may call,
// drawn with the app's own tokens so a spec widget looks like the rest of Home.
// Arguments are positional, in the order listed in WIDGET_LIBRARY. Keep that
// order: stored widgets have no prop names, so add new props only at the end.
import { Fragment, useMemo, type ReactNode } from "react";
import { ArrowDownRight, ArrowUpRight } from "lucide-react";
import { Bar, BarChart, CartesianGrid, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { useApp } from "../../lib/store";
import { openExternal } from "../../lib/openExternal";
import { cn } from "../../lib/cn";
import { Button as PageButton } from "../page/Page";
import { ChartTooltip, axisProps, barCursor, gridProps, useChartMotion } from "../charts/mono";
import { isCall, parse, resolve, type Call, type Value } from "./genuiSpec";

/** Name and positional props of every component; the sidecar's prompt lists the same (genuiSpec.test.ts checks). */
export const WIDGET_LIBRARY: Record<string, string[]> = {
  Stack: ["children", "direction"],
  Header: ["title", "subtitle"],
  Metric: ["label", "value", "change"],
  Text: ["text", "tone"],
  List: ["items"],
  Item: ["title", "detail", "meta"],
  Table: ["columns", "rows"],
  BarChart: ["labels", "series"],
  LineChart: ["labels", "series"],
  Series: ["name", "values"],
  Progress: ["label", "value", "max"],
  Tag: ["text"],
  Buttons: ["buttons"],
  Button: ["label", "action"],
  Separator: [],
};

/** Series colours in fixed order, never cycled: a sixth series is dropped. */
const SERIES = [1, 2, 3, 4, 5].map((n) => `rgb(var(--chart-${n}))`);

const str = (v: Value | undefined): string => (v === null || v === undefined || typeof v === "object" ? "" : String(v));
const num = (v: Value | undefined): number | null => (typeof v === "number" ? v : typeof v === "string" && v.trim() !== "" && !Number.isNaN(Number(v)) ? Number(v) : null);
const arr = (v: Value | undefined): Value[] => (Array.isArray(v) ? v : []);
const props = (c: Call): Record<string, Value> => Object.fromEntries((WIDGET_LIBRARY[c.$call] ?? []).map((k, i) => [k, c.args[i] ?? null]));

/** Renders a widget spec; what doesn't parse or isn't in the library is left out, not shown as an error. */
export function SpecWidget({ spec }: { spec: string }) {
  const root = useMemo(() => resolve(parse(spec)), [spec]);
  const body = node(root, "r");
  return (
    <div className="px-4 pb-4 text-[13px] text-ink" data-spec-widget>
      {body ?? <p className="text-[12.5px] text-ink-soft">This widget has nothing to show yet. Ask zWork to change it.</p>}
    </div>
  );
}

function node(v: Value, key: string): ReactNode {
  if (Array.isArray(v)) return v.map((x, i) => <Fragment key={i}>{node(x, `${key}.${i}`)}</Fragment>);
  if (typeof v === "string" || typeof v === "number") return <p key={key}>{v}</p>;
  if (!isCall(v) || !(v.$call in WIDGET_LIBRARY) || !(v.$call in RENDER)) return null;
  return <Fragment key={key}>{RENDER[v.$call](props(v), key)}</Fragment>;
}

type Seriesish = { name: string; values: (number | null)[] };
function series(v: Value): Seriesish[] {
  return arr(v)
    .filter(isCall)
    .filter((c) => c.$call === "Series")
    .slice(0, SERIES.length)
    .map((c) => ({ name: str(c.args[0]) || "Series", values: arr(c.args[1]).map(num) }));
}

function Chart({ kind, labels, list }: { kind: "bar" | "line"; labels: string[]; list: Seriesish[] }) {
  const motion = useChartMotion();
  if (list.length === 0 || labels.length === 0) return null;
  const rows = labels.map((label, i) => Object.fromEntries([["label", label], ...list.map((s, j) => [`s${j}`, s.values[i] ?? null])]));
  const common = { data: rows, margin: { top: 6, right: 4, bottom: 0, left: 0 } };
  const axes = (
    <>
      <CartesianGrid {...gridProps} />
      <XAxis dataKey="label" {...axisProps} interval="preserveStartEnd" />
      <YAxis {...axisProps} width={44} />
    </>
  );
  return (
    <figure className="space-y-2">
      {list.length > 1 && (
        <ul className="flex flex-wrap gap-x-3 gap-y-1 text-[12px] text-ink-soft">
          {list.map((s, j) => (
            <li key={s.name + j} className="flex items-center gap-1.5">
              <span aria-hidden className="h-2 w-2 rounded-full" style={{ background: SERIES[j] }} />
              {s.name}
            </li>
          ))}
        </ul>
      )}
      <div className="h-[140px]" aria-hidden>
        <ResponsiveContainer width="100%" height="100%">
          {kind === "bar" ? (
            <BarChart {...common} barCategoryGap="24%">
              {axes}
              <Tooltip cursor={barCursor} content={<ChartTooltip />} wrapperStyle={{ outline: "none" }} />
              {list.map((s, j) => (
                <Bar key={j} dataKey={`s${j}`} name={s.name} fill={SERIES[j]} stroke="rgb(var(--paper-raised))" strokeWidth={2} radius={[4, 4, 0, 0]} {...motion} />
              ))}
            </BarChart>
          ) : (
            <LineChart {...common}>
              {axes}
              <Tooltip content={<ChartTooltip />} wrapperStyle={{ outline: "none" }} />
              {list.map((s, j) => (
                <Line key={j} dataKey={`s${j}`} name={s.name} stroke={SERIES[j]} strokeWidth={2} dot={false} type="monotone" {...motion} />
              ))}
            </LineChart>
          )}
        </ResponsiveContainer>
      </div>
      <div className="sr-only">{/* a table ignores width: 1px, so a box clips it */}<table>
        <thead>
          <tr>
            <th scope="col">Label</th>
            {list.map((s, j) => (
              <th key={j} scope="col">{s.name}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {labels.map((l, i) => (
            <tr key={l + i}>
              <th scope="row">{l}</th>
              {list.map((s, j) => (
                <td key={j}>{s.values[i] ?? ""}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table></div>
    </figure>
  );
}

/** Runs a button's action: ask zWork in a new chat, or open a web link. */
function run(action: Value) {
  if (!isCall(action)) return;
  const arg = str(action.args[0]);
  if (action.$call === "@ToAssistant" && arg) {
    const { openLanding, send } = useApp.getState();
    openLanding();
    void send(arg);
  } else if (action.$call === "@OpenUrl" && /^https?:\/\//i.test(arg)) {
    void openExternal(arg);
  }
}

const RENDER: Record<string, (p: Record<string, Value>, key: string) => ReactNode> = {
  Stack: (p, key) => (
    <div className={cn("flex min-w-0", p.direction === "row" ? "flex-wrap gap-x-6 gap-y-3" : "flex-col gap-3")}>{node(arr(p.children), key)}</div>
  ),
  Header: (p) => (
    <div className="min-w-0">
      <p className="text-balance text-[14px] font-semibold text-ink">{str(p.title)}</p>
      {str(p.subtitle) && <p className="mt-0.5 text-[12px] text-ink-soft">{str(p.subtitle)}</p>}
    </div>
  ),
  Metric: (p) => {
    const change = str(p.change);
    const down = /^[-−]/.test(change);
    const up = /^\+/.test(change);
    return (
      <div className="min-w-0">
        <p className="truncate text-[12px] text-ink-soft" title={str(p.label)}>{str(p.label)}</p>
        <p className="mt-1 truncate text-[28px] font-semibold leading-none tracking-tight tabular-nums text-ink" title={str(p.value)}>
          {str(p.value)}
        </p>
        {change && (
          <p className="mt-1.5 flex items-center gap-1 text-[12px] tabular-nums text-ink-soft">
            {up && <ArrowUpRight aria-hidden className="h-3.5 w-3.5 text-success" />}
            {down && <ArrowDownRight aria-hidden className="h-3.5 w-3.5 text-error" />}
            {change}
          </p>
        )}
      </div>
    );
  },
  Text: (p) => <p className={cn("max-w-[68ch] break-words leading-relaxed", p.tone === "muted" ? "text-[12.5px] text-ink-soft" : "text-[13px] text-ink")}>{str(p.text)}</p>,
  List: (p, key) => <ul className="-my-1 divide-y divide-line-soft">{arr(p.items).map((x, i) => <li key={i}>{node(x, `${key}.${i}`)}</li>)}</ul>,
  Item: (p) => (
    <div className="flex items-baseline gap-3 py-1.5">
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] text-ink" title={str(p.title)}>{str(p.title)}</p>
        {str(p.detail) && <p className="truncate text-[12px] text-ink-soft" title={str(p.detail)}>{str(p.detail)}</p>}
      </div>
      {str(p.meta) && <span className="shrink-0 text-[12px] tabular-nums text-ink-soft">{str(p.meta)}</span>}
    </div>
  ),
  Table: (p) => (
    <div className="-mx-1 overflow-x-auto">
      <table className="w-full text-left text-[12.5px]">
        <thead>
          <tr className="border-b border-line">
            {arr(p.columns).map((c, i) => (
              <th key={i} scope="col" className="px-1 pb-1.5 font-medium text-ink-soft">{str(c)}</th>
            ))}
          </tr>
        </thead>
        <tbody className="divide-y divide-line-soft">
          {arr(p.rows).map((r, i) => (
            <tr key={i}>
              {arr(r).map((c, j) => (
                <td key={j} className={cn("px-1 py-1.5 text-ink", typeof c === "number" && "text-right tabular-nums")}>{str(c)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  ),
  BarChart: (p) => <Chart kind="bar" labels={arr(p.labels).map(str)} list={series(p.series)} />,
  LineChart: (p) => <Chart kind="line" labels={arr(p.labels).map(str)} list={series(p.series)} />,
  Series: () => null,
  Progress: (p) => {
    const value = num(p.value) ?? 0;
    const max = num(p.max) ?? 100;
    const pct = max > 0 ? Math.max(0, Math.min(100, (value / max) * 100)) : 0;
    return (
      <div>
        <div className="flex items-baseline justify-between gap-3 text-[12.5px]">
          <span className="min-w-0 truncate text-ink">{str(p.label)}</span>
          <span className="shrink-0 tabular-nums text-ink-soft">{num(p.max) === null ? `${Math.round(pct)}%` : `${value} of ${max}`}</span>
        </div>
        <div role="progressbar" aria-label={str(p.label)} aria-valuenow={value} aria-valuemin={0} aria-valuemax={max} className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-ink/10">
          <div className="h-full rounded-full bg-ink" style={{ width: `${pct}%` }} />
        </div>
      </div>
    );
  },
  Tag: (p) => <span className="inline-flex w-fit items-center rounded-md border border-line px-1.5 py-0.5 text-[11.5px] text-ink-soft">{str(p.text)}</span>,
  Buttons: (p, key) => <div className="flex flex-wrap gap-1.5">{node(arr(p.buttons), key)}</div>,
  Button: (p) => <PageButton onClick={() => run(p.action)}>{str(p.label)}</PageButton>,
  Separator: () => <hr className="border-line-soft" />,
};
