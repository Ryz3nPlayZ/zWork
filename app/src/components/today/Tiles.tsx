// Home's own tiles: the lead card (what's next, a few counts, a box to ask
// zWork), the week at a glance, and how often the user has chatted lately.
import { useState, type FormEvent } from "react";
import { ArrowUp } from "lucide-react";
import { Bar, BarChart, ResponsiveContainer, Tooltip, XAxis } from "recharts";
import type { ApiChatSummary, ScheduledTask, TodayMeeting, TodayResponse } from "../../lib/api";
import { useApp, type CalendarEvent } from "../../lib/store";
import { cn } from "../../lib/cn";
import { ChartTooltip, axisProps, barCursor, useChartMotion } from "../charts/mono";
import { addDays, startOfWeek, weekItems } from "../scheduled/week";

const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const DAY = 86_400_000;

/** "in 25 min", "in 2 h 5 min". */
function inTime(ms: number): string {
  const min = Math.max(1, Math.round(ms / 60_000));
  if (min < 60) return `in ${min} min`;
  const h = Math.floor(min / 60);
  const m = min % 60;
  return m ? `in ${h} h ${m} min` : `in ${h} h`;
}

function bounds(m: TodayMeeting): { start: number; end: number } {
  const start = new Date(m.start).getTime();
  return { start, end: m.end ? new Date(m.end).getTime() : start + 30 * 60_000 };
}

// ─── The lead card ───────────────────────────────────────────────────────────

/** Ink card at the top of Home: the meeting that's on or next, three counts, and a box to ask zWork. */
export function TodayCard({ data, now, jobsToday }: { data: TodayResponse; now: number; jobsToday: number }) {
  const setView = useApp((s) => s.setView);
  const timed = data.meetings.filter((m) => !m.all_day);
  const left = timed.filter((m) => bounds(m).end > now);
  const next = left[0];
  const on = next && bounds(next).start <= now;

  const label = !next
    ? "Rest of today"
    : on
      ? `On now, until ${clock(bounds(next).end)}`
      : `Next up, ${inTime(bounds(next).start - now)}`;

  return (
    <div className="flex flex-col gap-4 px-4 pb-4">
      <div className="flex flex-wrap items-end justify-between gap-x-8 gap-y-4">
        <div className="min-w-0 flex-1 basis-[240px]">
          <p className="text-[13px] text-paper/80">{label}</p>
          {next ? (
            <>
              <p className="mt-1 text-[40px] font-semibold leading-none tracking-tight tabular-nums text-paper">
                {on ? "Now" : clock(bounds(next).start)}
              </p>
              <p className="mt-2 truncate text-[15px] font-medium text-paper" title={next.title}>
                {next.title}
              </p>
            </>
          ) : (
            <>
              <p className="mt-1 text-[32px] font-semibold leading-tight tracking-tight text-paper">Nothing scheduled</p>
              <p className="mt-1 text-[13px] text-paper/80">
                {data.calendar.state === "not_connected" ? "Connect Google Calendar to see your meetings here." : "Your calendar is clear."}
              </p>
            </>
          )}
        </div>
        <ul className="grid min-w-0 grid-cols-3 gap-1">
          <Count value={left.length} label={left.length === 1 ? "meeting left" : "meetings left"} />
          <Count value={jobsToday} label={jobsToday === 1 ? "job today" : "jobs today"} onClick={() => setView("scheduled")} />
          <Count value={data.inbox_unread} label="in Inbox" onClick={() => setView("inbox")} />
        </ul>
      </div>
      <AskBox />
    </div>
  );
}

function Count({ value, label, onClick }: { value: number; label: string; onClick?: () => void }) {
  const body = (
    <>
      <span className="text-[28px] font-semibold leading-none tabular-nums text-paper">{value}</span>
      <span className="mt-1.5 text-[12px] leading-snug text-paper/80">{label}</span>
    </>
  );
  const box = "flex h-full w-full min-w-0 flex-col rounded-xl px-3 py-2 text-left";
  return (
    <li>
      {onClick ? (
        <button type="button" onClick={onClick} className={cn(box, "press ring-focus transition-colors duration-[140ms] ease-smooth hover:bg-paper/10")}>
          {body}
        </button>
      ) : (
        <div className={box}>{body}</div>
      )}
    </li>
  );
}

/** Ask straight from Home: opens a new chat with the question already sent. */
function AskBox() {
  const [text, setText] = useState("");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const q = text.trim();
    if (!q) return;
    const { openLanding, send } = useApp.getState();
    openLanding();
    void send(q);
    setText("");
  };
  return (
    <form onSubmit={submit} className="flex items-center gap-1 rounded-xl bg-paper p-1 pl-3.5">
      <input
        value={text}
        onChange={(e) => setText(e.target.value)}
        placeholder="Ask zWork anything"
        aria-label="Ask zWork"
        className="h-8 min-w-0 flex-1 bg-transparent text-[13.5px] text-ink placeholder:text-ink-muted focus:outline-none"
      />
      <button
        type="submit"
        aria-label="Ask"
        disabled={!text.trim()}
        className="press ring-focus inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-ink text-paper transition-opacity duration-[140ms] ease-out disabled:cursor-not-allowed disabled:opacity-40 [&_svg]:h-4 [&_svg]:w-4"
      >
        <ArrowUp />
      </button>
    </form>
  );
}

// ─── The week at a glance ────────────────────────────────────────────────────

/** Meetings in blue, scheduled jobs in terracotta, here and in the week calendar. */
const MEETING = "rgb(var(--chart-1))";
const JOB = "rgb(var(--chart-2))";

export type WeekPick = "this" | "next";

/** How full each day of the week is: one stacked bar a day, meetings and jobs. */
export function WeekPulse({ tasks, events, now, pick }: { tasks: ScheduledTask[]; events: CalendarEvent[]; now: number; pick: WeekPick }) {
  const motion = useChartMotion();
  const start = addDays(startOfWeek(new Date(now)), pick === "next" ? 7 : 0);
  const rows = weekItems(tasks, events, start, now).map((items, i) => {
      const d = addDays(start, i);
      return {
        day: d.toLocaleDateString([], { weekday: "narrow" }),
        full: d.toLocaleDateString([], { weekday: "long", month: "short", day: "numeric" }),
        short: d.toLocaleDateString([], { weekday: "short" }),
        today: d.getTime() <= now && now < d.getTime() + DAY,
        meetings: items.filter((x) => x.kind === "meeting").length,
        jobs: items.filter((x) => x.kind !== "meeting").length,
      };
  });
  const meetings = rows.reduce((n, r) => n + r.meetings, 0);
  const jobs = rows.reduce((n, r) => n + r.jobs, 0);
  const busiest = rows.reduce((a, b) => (b.meetings + b.jobs > a.meetings + a.jobs ? b : a), rows[0]!);

  return (
    <div className="px-4 pb-4">
      <div className="flex items-end justify-between gap-3">
        <div className="min-w-0">
          <p className="text-[36px] font-semibold leading-none tracking-tight tabular-nums text-ink">{meetings + jobs}</p>
          <p className="mt-1.5 text-[12px] leading-snug text-ink-soft">
            {meetings + jobs === 0
              ? "Nothing planned yet"
              : `things planned, most on ${busiest.short}`}
          </p>
        </div>
        <ul className="shrink-0 space-y-1 text-[12px] text-ink-soft">
          <li className="flex items-center gap-1.5">
            <span aria-hidden className="h-2 w-2 rounded-full bg-chart-1" />
            <span className="tabular-nums text-ink">{meetings}</span> {meetings === 1 ? "meeting" : "meetings"}
          </li>
          <li className="flex items-center gap-1.5">
            <span aria-hidden className="h-2 w-2 rounded-full bg-chart-2" />
            <span className="tabular-nums text-ink">{jobs}</span> {jobs === 1 ? "job" : "jobs"}
          </li>
        </ul>
      </div>
      <div className="mt-3 h-[112px]" aria-hidden>
        <ResponsiveContainer width="100%" height="100%">
          <BarChart data={rows} margin={{ top: 4, right: 0, bottom: 0, left: 0 }} barCategoryGap="22%">
            <XAxis
              dataKey="full"
              {...axisProps}
              interval={0}
              tick={({ x, y, payload, index }: { x: number; y: number; payload: { value: string }; index: number }) => (
                <text
                  x={x}
                  y={y + 10}
                  textAnchor="middle"
                  fontSize={11}
                  fontWeight={rows[index]?.today ? 600 : 400}
                  fill={rows[index]?.today ? "rgb(var(--ink))" : "rgb(var(--ink-muted))"}
                >
                  {rows[index]?.day ?? payload.value.slice(0, 1)}
                </text>
              )}
            />
            <Tooltip
              cursor={barCursor}
              content={<ChartTooltip />}
              wrapperStyle={{ outline: "none" }}
            />
            {/* A 2px paper gap between the two segments, and a floor so empty days still show a day. */}
            <Bar dataKey="meetings" name="Meetings" stackId="d" fill={MEETING} stroke="rgb(var(--paper-raised))" strokeWidth={2} {...motion} />
            <Bar dataKey="jobs" name="Jobs" stackId="d" fill={JOB} stroke="rgb(var(--paper-raised))" strokeWidth={2} radius={[4, 4, 0, 0]} {...motion} />
          </BarChart>
        </ResponsiveContainer>
      </div>
      <div className="sr-only">{/* a table ignores width: 1px, so a box clips it */}<table>
        <caption>Meetings and jobs each day</caption>
        <tbody>
          {rows.map((r) => (
            <tr key={r.full}>
              <th scope="row">{r.full}</th>
              <td>{r.meetings} meetings</td>
              <td>{r.jobs} jobs</td>
            </tr>
          ))}
        </tbody>
      </table></div>
    </div>
  );
}

// ─── Chats lately ────────────────────────────────────────────────────────────

export type SpanPick = "3m" | "6m";

/** A calendar heatmap of chats started per day, a column per week, darker for busier days. */
export function ChatHeatmap({ chats, now, pick }: { chats: ApiChatSummary[]; now: number; pick: SpanPick }) {
  const weeks = pick === "3m" ? 13 : 26;
  const first = addDays(startOfWeek(new Date(now)), -7 * (weeks - 1));
  const counts = new Map<number, number>();
  for (const c of chats) {
    const t = c.created_at < 1e12 ? c.created_at * 1000 : c.created_at; // seconds or ms
    const i = Math.floor((t - first.getTime()) / DAY);
    if (i >= 0 && i < weeks * 7) counts.set(i, (counts.get(i) ?? 0) + 1);
  }
  const max = Math.max(1, ...counts.values());
  const month = chats.filter((c) => {
    const t = c.created_at < 1e12 ? c.created_at * 1000 : c.created_at;
    return now - t < 30 * DAY;
  }).length;
  // Four steps of ink plus an empty well: sequential, one hue.
  const shade = (n: number) => (n === 0 ? 0.07 : 0.25 + 0.75 * Math.ceil((n / max) * 3) / 3);
  const todayIndex = Math.floor((now - first.getTime()) / DAY);
  const cell = 10;
  const gap = 2;

  return (
    <div className="px-4 pb-4">
      <p className="text-[36px] font-semibold leading-none tracking-tight tabular-nums text-ink">{month}</p>
      <p className="mt-1.5 text-[12px] leading-snug text-ink-soft">
        {month === 0 ? "No chats in the last 30 days" : month === 1 ? "chat in the last 30 days" : "chats in the last 30 days"}
      </p>
      <svg
        className="mt-3 block w-full"
        viewBox={`0 0 ${weeks * (cell + gap) - gap} ${7 * (cell + gap) - gap}`}
        role="img"
        aria-label={`Chats started each day over the last ${weeks} weeks. ${month} in the last 30 days.`}
      >
        {Array.from({ length: weeks * 7 }, (_, i) => {
          if (i > todayIndex) return null;
          const n = counts.get(i) ?? 0;
          const day = addDays(first, i);
          return (
            <rect
              key={i}
              x={Math.floor(i / 7) * (cell + gap)}
              y={(i % 7) * (cell + gap)}
              width={cell}
              height={cell}
              rx={2}
              fill={`rgb(var(--ink) / ${shade(n)})`}
              stroke={i === todayIndex ? "rgb(var(--ink))" : "none"}
              strokeWidth={i === todayIndex ? 1.5 : 0}
            >
              <title>{`${day.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" })}: ${n === 0 ? "no chats" : n === 1 ? "1 chat" : `${n} chats`}`}</title>
            </rect>
          );
        })}
      </svg>
      <div className="mt-2 flex items-center justify-end gap-1 text-[11px] text-ink-soft" aria-hidden>
        Fewer
        {[0, 1, 2, 3].map((s) => (
          <span key={s} className="h-2 w-2 rounded-[2px]" style={{ backgroundColor: `rgb(var(--ink) / ${s === 0 ? 0.07 : 0.25 + 0.25 * s})` }} />
        ))}
        More
      </div>
    </div>
  );
}
