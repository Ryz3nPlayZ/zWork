import type { ReactNode } from "react";
import { cn } from "../../lib/cn";

/** A solid card. Over a wallpaper bg-paper stays opaque (bg-paper-raised
 *  would turn into a 5% tint), and the hairline ring gives it its edge. */
// A real surface with a visible edge: a 0.5px, 10% ring on the page colour read as nearly nothing, mostly in dark.
export const settingsCard = "rounded-2xl border border-line bg-paper-raised/50";

/** Title and one line of explanation at the top of a settings page. */
export function PanelHeader({ title, description, action }: { title: string; description?: ReactNode; action?: ReactNode }) {
  return (
    <div className="flex items-start justify-between gap-4">
      <div className="min-w-0">
        <h2 className="text-[17px] font-semibold tracking-tight text-ink">{title}</h2>
        {description && <p className="mt-1 text-[13px] leading-5 text-ink-muted">{description}</p>}
      </div>
      {action && <div className="shrink-0">{action}</div>}
    </div>
  );
}

/** A titled card of rows divided by hairlines. */
export function Group({
  title,
  hint,
  action,
  children,
  className,
}: {
  title?: string;
  hint?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section>
      {(title || action) && (
        <div className="mb-2.5 flex items-end justify-between gap-4">
          <div className="min-w-0">
            {title && <h3 className="text-[13.5px] font-semibold text-ink">{title}</h3>}
            {hint && <p className="mt-0.5 text-[12px] leading-relaxed text-ink-muted">{hint}</p>}
          </div>
          {action && <div className="shrink-0">{action}</div>}
        </div>
      )}
      <div className={cn(settingsCard, "divide-y divide-line-soft px-4", className)}>{children}</div>
    </section>
  );
}

/** One setting: label and hint on the left, the control on the right
 *  (or under it with `stack`). */
export function Row({
  label,
  hint,
  badge,
  children,
  stack,
}: {
  label: ReactNode;
  hint?: ReactNode;
  badge?: ReactNode;
  children?: ReactNode;
  stack?: boolean;
}) {
  return (
    <div className={cn("py-3.5", stack ? "space-y-2.5" : "flex items-center justify-between gap-4")}>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2 text-[13px] font-medium text-ink">
          <span>{label}</span>
          {badge}
        </div>
        {hint && <div className="mt-0.5 text-[11.5px] leading-relaxed text-ink-muted">{hint}</div>}
      </div>
      {children && <div className={cn(stack ? "" : "flex shrink-0 items-center gap-2")}>{children}</div>}
    </div>
  );
}
