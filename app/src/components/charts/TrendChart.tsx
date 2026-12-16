// A value per day as a rounded area or rounded bars, from mono-charts'
// MonoRoundedAreaChart and MonoRoundedBarChart (MIT, see ./LICENSE).
import { useId } from "react";
import { Area, AreaChart, Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { ChartTooltip, INK, Stage, axisProps, barCursor, gridProps, useChartMotion } from "./mono";

export interface TrendPoint {
  /** Unique, e.g. the date. */
  key: string;
  /** Short axis label. */
  tick: string;
  /** Full label for the tooltip and the table. */
  label: string;
  value: number;
}

export function TrendChart({
  kind,
  data,
  title,
  seriesName,
  format,
  height = 180,
  integer = false,
}: {
  kind: "area" | "bar";
  data: TrendPoint[];
  /** What the chart answers; read out by screen readers and used as the table caption. */
  title: string;
  seriesName: string;
  format: (v: number) => string;
  height?: number;
  /** Counts: no half steps on the axis. */
  integer?: boolean;
}) {
  const motion = useChartMotion();
  const gradient = `fill-${useId().replace(/:/g, "")}`;
  const byKey = new Map(data.map((d) => [d.key, d]));
  const common = {
    data,
    margin: { top: 8, right: 8, left: 0, bottom: 0 },
    accessibilityLayer: true,
  };
  const axes = (
    <>
      <CartesianGrid {...gridProps} />
      <XAxis dataKey="key" {...axisProps} tickFormatter={(k: string) => byKey.get(k)?.tick ?? k} interval="preserveStartEnd" minTickGap={16} tickMargin={6} />
      <YAxis {...axisProps} width={44} allowDecimals={!integer} tickFormatter={format} />
      <Tooltip
        cursor={kind === "bar" ? barCursor : { stroke: "rgb(var(--ink) / 0.25)", strokeDasharray: "2 2" }}
        content={<ChartTooltip labelFormatter={(k) => byKey.get(String(k))?.label ?? k} valueFormatter={(v) => format(v)} />}
        isAnimationActive={false}
      />
    </>
  );

  return (
    <figure role="group" aria-label={title} className="m-0">
      <Stage>
        <div style={{ height }}>
          <ResponsiveContainer width="100%" height="100%">
            {kind === "area" ? (
              <AreaChart {...common}>
                <defs>
                  <linearGradient id={gradient} x1="0" y1="0" x2="0" y2="1">
                    <stop offset="0%" stopColor={INK} stopOpacity={0.22} />
                    <stop offset="100%" stopColor={INK} stopOpacity={0} />
                  </linearGradient>
                </defs>
                {axes}
                <Area
                  type="monotone"
                  dataKey="value"
                  name={seriesName}
                  stroke={INK}
                  strokeWidth={2.5}
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  fill={`url(#${gradient})`}
                  activeDot={{ r: 4, fill: INK, stroke: "rgb(var(--paper-sunken))", strokeWidth: 2 }}
                  {...motion}
                />
              </AreaChart>
            ) : (
              <BarChart {...common}>
                {axes}
                <Bar dataKey="value" name={seriesName} fill={INK} radius={[6, 6, 6, 6]} maxBarSize={18} minPointSize={(v) => (v ? 3 : 0)} {...motion} />
              </BarChart>
            )}
          </ResponsiveContainer>
        </div>
      </Stage>
      <div className="sr-only">{/* a table ignores width: 1px, so a box clips it */}<table>
        <caption>{title}</caption>
        <thead>
          <tr>
            <th scope="col">Day</th>
            <th scope="col">{seriesName}</th>
          </tr>
        </thead>
        <tbody>
          {data.map((d) => (
            <tr key={d.key}>
              <td>{d.label}</td>
              <td>{format(d.value)}</td>
            </tr>
          ))}
        </tbody>
      </table></div>
    </figure>
  );
}
