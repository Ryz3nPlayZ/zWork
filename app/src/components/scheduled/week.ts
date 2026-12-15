import type { ScheduledTask } from "../../lib/api";
import type { CalendarEvent } from "../../lib/store";

/** Interval jobs more often than this show once per day ("Every 2 hours") instead of one entry per run. */
const SPREAD_BELOW_MIN = 360;

export type WeekItem =
  | { kind: "run"; key: string; task: ScheduledTask; at: number; past: boolean }
  | { kind: "repeat"; key: string; task: ScheduledTask; past: boolean }
  | { kind: "meeting"; key: string; event: CalendarEvent; at: number | null; past: boolean };

/** Monday 00:00 local time of the week holding `d`. */
export function startOfWeek(d: Date): Date {
  const s = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  s.setDate(s.getDate() - ((s.getDay() + 6) % 7));
  return s;
}

export function addDays(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
}

function at(day: Date, hhmm: string): number | null {
  const [h, m] = hhmm.split(":").map(Number);
  if (Number.isNaN(h) || Number.isNaN(m)) return null;
  return new Date(day.getFullYear(), day.getMonth(), day.getDate(), h, m).getTime();
}

function isoDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/**
 * Every run of the turned-on clock jobs, and every saved meeting, in the 7 days
 * from `weekStart`, one sorted list per day. Email jobs have no time, so they are left out.
 */
export function weekItems(tasks: ScheduledTask[], events: CalendarEvent[], weekStart: Date, now: number): WeekItem[][] {
  const days = Array.from({ length: 7 }, (_, i) => addDays(weekStart, i));
  const out: WeekItem[][] = days.map(() => []);
  const weekEnd = addDays(weekStart, 7).getTime();
  const dayIndex = (ms: number) => days.findIndex((d, i) => ms >= d.getTime() && ms < (days[i + 1]?.getTime() ?? weekEnd));

  for (const t of tasks) {
    if (!t.enabled || t.trigger_type === "email") continue;
    if (t.interval_minutes) {
      if (t.interval_minutes < SPREAD_BELOW_MIN) {
        days.forEach((d, i) => {
          const end = addDays(d, 1).getTime();
          if (end > t.created_at) out[i].push({ kind: "repeat", key: `${t.id}-${i}`, task: t, past: end <= now });
        });
        continue;
      }
      const step = t.interval_minutes * 60_000;
      const anchor = t.next_run_at ?? t.created_at;
      for (let ms = anchor + Math.ceil((weekStart.getTime() - anchor) / step) * step; ms < weekEnd; ms += step) {
        if (ms < t.created_at) continue;
        out[dayIndex(ms)].push({ kind: "run", key: `${t.id}-${ms}`, task: t, at: ms, past: ms < now });
      }
    } else if (t.daily_time) {
      const wd = t.daily_weekdays ?? [];
      days.forEach((d, i) => {
        if (wd.length > 0 && !wd.includes(d.getDay())) return;
        const ms = at(d, t.daily_time!);
        if (ms === null || ms < t.created_at - 60_000) return;
        out[i].push({ kind: "run", key: `${t.id}-${ms}`, task: t, at: ms, past: ms < now });
      });
    }
  }

  for (const e of events) {
    const i = days.findIndex((d) => isoDate(d) === e.date);
    if (i < 0) continue;
    const start = e.start_time ? at(days[i], e.start_time) : null;
    const end = e.end_time ? at(days[i], e.end_time) : start;
    out[i].push({ kind: "meeting", key: `ev-${e.id}`, event: e, at: start, past: (end ?? addDays(days[i], 1).getTime()) <= now });
  }

  // Whole-day things first, then by time.
  const when = (x: WeekItem) => (x.kind === "repeat" ? -1 : x.kind === "meeting" && x.at === null ? -1 : x.at!);
  for (const list of out) list.sort((a, b) => when(a) - when(b));
  return out;
}
