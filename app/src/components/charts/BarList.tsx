// Ranked rows with a rounded bar each, the horizontal take on mono-charts'
// rounded bars (MIT, see ./LICENSE). Plain HTML so long names wrap and truncate.
import type { ReactNode } from "react";

export interface BarListItem {
  key: string;
  label: string;
  /** Sets the bar length, relative to the largest item. */
  value: number;
  /** What the row says on the right, e.g. "12 replies". */
  valueText: string;
  /** A second, quieter line under the label. */
  meta?: ReactNode;
  icon?: ReactNode;
  onClick?: () => void;
}

export function BarList({ items, label }: { items: BarListItem[]; label: string }) {
  const max = Math.max(0, ...items.map((i) => i.value));
  return (
    <ul aria-label={label} className="flex flex-col gap-1">
      {items.map((item) => {
        const body = (
          <>
            <div className="flex items-baseline gap-3">
              {item.icon && <span className="self-center text-ink-muted [&>svg]:h-3.5 [&>svg]:w-3.5">{item.icon}</span>}
              <span className="min-w-0 flex-1 truncate text-[13px] text-ink" title={item.label}>
                {item.label}
              </span>
              <span className="shrink-0 text-[12.5px] tabular-nums text-ink-muted">{item.valueText}</span>
            </div>
            {item.meta && <div className="mt-0.5 truncate text-[12px] text-ink-muted">{item.meta}</div>}
            <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-ink/[0.07]" aria-hidden>
              <div
                className="h-full rounded-full bg-ink transition-transform duration-300 ease-smooth motion-reduce:transition-none"
                // Slide a full-length bar in from the left, so its rounded end keeps its shape.
                style={{ transform: `translateX(-${100 - (max > 0 ? Math.max(3, (item.value / max) * 100) : 0)}%)` }}
              />
            </div>
          </>
        );
        return (
          <li key={item.key}>
            {item.onClick ? (
              <button
                type="button"
                onClick={item.onClick}
                className="ring-focus press w-full rounded-lg px-2 py-2 text-left transition-colors duration-150 hover:bg-state-hover"
              >
                {body}
              </button>
            ) : (
              <div className="px-2 py-2">{body}</div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
