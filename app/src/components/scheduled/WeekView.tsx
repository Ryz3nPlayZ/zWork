import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { CalendarDays, ChevronLeft, ChevronRight, Users } from "lucide-react";
import type { ScheduledTask } from "../../lib/api";
import type { CalendarEvent } from "../../lib/store";
import { cn } from "../../lib/cn";
import { IconButton } from "../IconButton";
import { Button, EmptyState } from "../page/Page";
import { describeInterval } from "./describe";
import { addDays, startOfWeek, weekItems, type WeekItem } from "./week";

/** Below this width the 7 columns get too thin to read, so the week turns into a list of days. */
const GRID_MIN_WIDTH = 720;

const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const rangeFormat = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });

function useWide() {
  const ref = useRef<HTMLDivElement>(null);
  const [wide, setWide] = useState(true);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => setWide(e.contentRect.width >= GRID_MIN_WIDTH));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, wide] as const;
}

function sameDay(d: Date, ms: number) {
  const n = new Date(ms);
  return d.getFullYear() === n.getFullYear() && d.getMonth() === n.getMonth() && d.getDate() === n.getDate();
}

/** A read-only week: when each scheduled task runs, plus meetings saved in zWork. */
export function WeekView({
  tasks,
  events,
  onOpenTask,
  onStartChat,
  embedded = false,
  actions,
}: {
  tasks: ScheduledTask[];
  events: CalendarEvent[];
  onOpenTask: (t: ScheduledTask) => void;
  onStartChat: () => void;
  /** Inside a Home block: no frame of its own, and an empty week still shows. */
  embedded?: boolean;
  /** Extra buttons before "Today" in the toolbar. */
  actions?: ReactNode;
}) {
  const [now, setNow] = useState(() => Date.now());
  const [weekStart, setWeekStart] = useState(() => startOfWeek(new Date()));
  const [ref, wide] = useWide();

  // Keep "Now" and what counts as done current while the page is open.
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(id);
  }, []);

  const thisWeek = startOfWeek(new Date(now)).getTime();
  const days = useMemo(() => weekItems(tasks, events, weekStart, now), [tasks, events, weekStart, now]);
  const onClock = tasks.some((t) => t.enabled && t.trigger_type !== "email");
  const byEmail = tasks.filter((t) => t.enabled && t.trigger_type === "email").length;
  const paused = tasks.filter((t) => !t.enabled).length;

  if (!embedded && !onClock && events.length === 0) {
    return (
      <EmptyState
        compact
        icon={<CalendarDays />}
        title="Nothing on your calendar yet"
        body="Ask zWork in a chat, like “every Monday at 9, list my unpaid invoices”, or describe a task in the box above. It shows up here on the days it runs."
        action={<Button onClick={onStartChat}>Start a chat</Button>}
      />
    );
  }

  const notes = [
    byEmail > 0 && (byEmail === 1 ? "1 task runs when an email arrives, so it isn't on the calendar." : `${byEmail} tasks run when an email arrives, so they aren't on the calendar.`),
    paused > 0 && (paused === 1 ? "1 paused task isn't shown." : `${paused} paused tasks aren't shown.`),
    embedded && days.every((d) => d.length === 0) && "Nothing planned this week yet.",
  ].filter(Boolean);

  return (
    <div ref={ref} role="region" aria-label="Week calendar">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-[13px] font-semibold tabular-nums text-ink" aria-live="polite">
          {rangeFormat.formatRange(weekStart, addDays(weekStart, 6))}
        </h2>
        <div className="flex flex-wrap items-center gap-1.5">
          {actions}
          <Button disabled={weekStart.getTime() === thisWeek} onClick={() => setWeekStart(new Date(thisWeek))}>
            Today
          </Button>
          <IconButton variant="outline" label="Previous week" icon={<ChevronLeft />} onClick={() => setWeekStart((w) => addDays(w, -7))} />
          <IconButton variant="outline" label="Next week" icon={<ChevronRight />} onClick={() => setWeekStart((w) => addDays(w, 7))} />
        </div>
      </div>

      <div
        className={cn(
          embedded ? "overflow-hidden rounded-xl border border-line-soft bg-paper" : "overflow-hidden rounded-2xl border border-line bg-paper",
          wide ? "grid grid-cols-7 divide-x divide-line-soft" : "divide-y divide-line-soft",
        )}
      >
        {days.map((items, i) => {
          const day = addDays(weekStart, i);
          const isToday = sameDay(day, now);
          const upcoming = isToday ? items.findIndex((x) => !x.past) : -2;
          return (
            <section
              key={day.getTime()}
              aria-label={day.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" }) + (isToday ? ", today" : "")}
              aria-current={isToday ? "date" : undefined}
              className={cn(
                "min-w-0",
                isToday && "bg-paper-raised",
                wide ? cn("flex flex-col px-1.5 pb-2 pt-2.5", embedded ? "min-h-[132px]" : "min-h-[220px]") : "flex gap-3 px-3 py-2.5",
              )}
            >
              <DayLabel day={day} isToday={isToday} wide={wide} />
              <ul className={cn("flex min-w-0 flex-1 flex-col gap-0.5", wide && "mt-2")}>
                {items.length === 0 && !wide && <li className="px-2 py-1 text-[12px] text-ink-soft">Nothing scheduled</li>}
                {items.map((item, j) => (
                  <li key={item.key}>
                    {j === upcoming && <NowLine />}
                    <Item item={item} onOpenTask={onOpenTask} />
                  </li>
                ))}
                {upcoming === -1 && items.length > 0 && (
                  <li>
                    <NowLine />
                  </li>
                )}
              </ul>
            </section>
          );
        })}
      </div>

      {notes.length > 0 && <p className="mt-2.5 text-[12px] text-ink-soft">{notes.join(" ")}</p>}
    </div>
  );
}

function DayLabel({ day, isToday, wide }: { day: Date; isToday: boolean; wide: boolean }) {
  return (
    <h3 className={cn("flex shrink-0 items-center gap-1.5 text-[12px]", wide ? "px-1.5" : "w-[76px] self-start pt-0.5")}>
      <span className={cn("font-medium", isToday ? "text-ink" : "text-ink-muted")}>
        {day.toLocaleDateString(undefined, { weekday: "short" })}
      </span>
      <span
        className={cn(
          "inline-flex h-[22px] min-w-[22px] items-center justify-center rounded-full px-1 font-semibold tabular-nums",
          isToday ? "bg-ink text-paper" : "text-ink",
        )}
      >
        {day.getDate()}
      </span>
    </h3>
  );
}

/** Where today stands between what already ran and what is still to come. */
function NowLine() {
  return (
    <div className="flex items-center gap-1.5 px-2 py-1" aria-hidden>
      <span className="text-[10.5px] font-semibold text-ink">Now</span>
      <span className="h-px flex-1 bg-ink" />
    </div>
  );
}

function Item({ item, onOpenTask }: { item: WeekItem; onOpenTask: (t: ScheduledTask) => void }) {
  const time =
    item.kind === "repeat" ? describeInterval(item.task.interval_minutes!) : item.at === null ? "All day" : clock(item.at);
  const title = item.kind === "meeting" ? item.event.title : item.task.title;
  const body = (
    <>
      <span className="flex min-w-0 items-center gap-1 text-[11.5px] tabular-nums text-ink-soft">
        {item.kind === "meeting" && <Users className="h-3 w-3 shrink-0" aria-label="Meeting" role="img" />}
        <span className="truncate">{time}</span>
      </span>
      <span className={cn("line-clamp-2 break-words text-[12.5px] leading-snug", item.past ? "text-ink-soft" : "text-ink")}>
        {title}
      </span>
    </>
  );
  // Meetings blue, jobs terracotta: the same marks as Home's week chart. Text stays ink.
  const box = cn(
    "flex w-full min-w-0 flex-col gap-0.5 rounded-lg border-l-2 px-2 py-1.5 text-left",
    item.kind === "meeting" ? "border-chart-1 bg-chart-1/10" : "border-chart-2 bg-chart-2/10",
  );
  if (item.kind === "meeting") {
    return (
      <div className={box} title={title}>
        {body}
      </div>
    );
  }
  return (
    <button
      type="button"
      title={title}
      onClick={() => onOpenTask(item.task)}
      className={cn(box, "press ring-focus transition-colors duration-[140ms] ease-out hover:bg-chart-2/15")}
    >
      {body}
    </button>
  );
}
