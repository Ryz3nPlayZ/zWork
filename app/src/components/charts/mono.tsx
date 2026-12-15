// Shared look for zWork's charts, adapted from mono-charts (MIT, see ./LICENSE):
// one ink color, a second series as a faint tint of it, a sunken stage, dashed
// horizontal grid, axes without lines, fully rounded bars and a short ease-out draw.
import type { ReactNode } from "react";
import { useReducedMotion } from "framer-motion";
import { cn } from "../../lib/cn";

export const INK = "rgb(var(--ink))";
/** The quiet partner of INK: a track, a comparison series, a hover column. */
export const INK_SOFT = "rgb(var(--ink) / 0.14)";
export const GRID = "rgb(var(--ink) / 0.09)";

export const gridProps = { strokeDasharray: "2 2", vertical: false, stroke: GRID } as const;

/** Axis text is read, so it uses ink-muted (AA on every surface), not ink-faint. */
export const axisProps = {
  tickLine: false,
  axisLine: false,
  tick: { fontSize: 11, fill: "rgb(var(--ink-muted))" },
} as const;

/** The draw-in: 280ms, ease-out, and none at all with reduced motion. */
export function useChartMotion() {
  const reduce = useReducedMotion();
  return { isAnimationActive: !reduce, animationDuration: 280, animationEasing: "ease-out" as const };
}

/** The inset panel a chart is drawn on. Cards around it use p-4 or more, so its radius is free. */
export function Stage({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={cn("relative rounded-xl bg-paper-sunken p-2", className)}>{children}</div>;
}

export interface TooltipRow {
  name?: string | number;
  value?: number | string | (number | string)[];
  color?: string;
  dataKey?: string | number;
}

/** Recharts tooltip content: the label over a hairline, then one row per series with its swatch. */
export function ChartTooltip({
  active,
  payload,
  label,
  labelFormatter,
  valueFormatter,
}: {
  active?: boolean;
  payload?: TooltipRow[];
  label?: string | number;
  labelFormatter?: (label: string | number) => ReactNode;
  valueFormatter?: (value: number, name: string) => ReactNode;
}) {
  if (!active || !payload?.length) return null;
  return (
    <div role="tooltip" className="pointer-events-none min-w-[120px] rounded-xl border border-line bg-paper px-3 py-2 text-[12px] shadow-md">
      {label !== undefined && label !== "" && (
        <div className="mb-1.5 border-b border-line pb-1 font-medium text-ink">
          {labelFormatter ? labelFormatter(label) : label}
        </div>
      )}
      <div className="flex flex-col gap-1">
        {payload.map((p, i) => {
          const name = String(p.name ?? p.dataKey ?? "");
          const v = Array.isArray(p.value) ? p.value.join("–") : p.value;
          return (
            <div key={i} className="flex items-center justify-between gap-4">
              <span className="flex min-w-0 items-center gap-1.5 text-ink-muted">
                <span className="h-2 w-2 shrink-0 rounded-full" style={{ backgroundColor: p.color || INK }} aria-hidden />
                <span className="truncate">{name}</span>
              </span>
              <span className="font-semibold tabular-nums text-ink">
                {valueFormatter && typeof v === "number" ? valueFormatter(v, name) : typeof v === "number" ? v.toLocaleString() : v}
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** The hover column behind bars: a soft ink wash with the bars' rounding. */
export const barCursor = { fill: "rgb(var(--ink) / 0.06)", radius: 6 } as const;
