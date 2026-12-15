// A share of a limit as a rounded 240° arc, from mono-charts' MonoRoundedGaugeArc (MIT, see ./LICENSE).
import { Cell, Pie, PieChart } from "recharts";
import { INK, INK_SOFT, useChartMotion } from "./mono";

const TONE = { ink: INK, warning: "rgb(var(--warning))", error: "rgb(var(--error))" } as const;

/** `pct` 0-100. The caller writes the number and status in text; the arc only repeats them. */
export function GaugeArc({ pct, tone = "ink", size = 132 }: { pct: number; tone?: keyof typeof TONE; size?: number }) {
  const motion = useChartMotion();
  const used = Math.max(0, Math.min(100, pct));
  // A zero-width slice still draws its rounded caps, so leave empty parts out.
  const data = [
    { name: "used", value: used, fill: TONE[tone] },
    { name: "left", value: 100 - used, fill: INK_SOFT },
  ].filter((d) => d.value > 0);
  const outer = size / 2 - 2;
  return (
    <PieChart width={size} height={Math.round(size * 0.78)} aria-hidden>
      <Pie
        data={data}
        dataKey="value"
        cx="50%"
        cy={size / 2}
        startAngle={210}
        endAngle={-30}
        innerRadius={outer - 11}
        outerRadius={outer}
        cornerRadius={6}
        paddingAngle={data.length > 1 ? 3 : 0}
        stroke="none"
        {...motion}
      >
        {data.map((d) => (
          <Cell key={d.name} fill={d.fill} />
        ))}
      </Pie>
    </PieChart>
  );
}
