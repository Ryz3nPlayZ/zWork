import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AlertTriangle, Loader2, LogIn } from "lucide-react";
import { cn } from "../lib/cn";
import { useApp } from "../lib/store";
import {
  CloudFetchError,
  fetchAnalyticsSummary,
  isWebAuthClient,
  startWebGoogleSignIn,
  type AnalyticsDay,
  type AnalyticsSummary,
} from "../lib/cloud";
import { Button, PageShell, Segmented } from "./page/Page";
import { GaugeArc } from "./charts/GaugeArc";
import { TrendChart } from "./charts/TrendChart";
import { MonthUsage, StatusTag } from "./MonthUsage";

const DAY_MS = 86_400_000;
const number = new Intl.NumberFormat();
const compact = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 });

/** The gateway buckets by UTC day, so every cloud date on this page is a UTC day. */
function utcToday(): number {
  const now = new Date();
  return Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
}

function dayKey(ms: number): string {
  return new Date(ms).toISOString().slice(0, 10);
}

function dayLabel(ms: number, opts: Intl.DateTimeFormatOptions): string {
  return new Date(ms).toLocaleDateString(undefined, { ...opts, timeZone: "UTC" });
}

function plural(n: number, one: string, many: string): string {
  return `${number.format(n)} ${n === 1 ? one : many}`;
}

function formatCount(n: number): string {
  return n >= 10_000 ? compact.format(n) : number.format(n);
}

interface Day {
  ms: number;
  /** Messages: each new request, from you or a scheduled task. */
  messages: number;
}

/** One entry per day for the last `days` days, oldest first; missing days are zero. */
function lastDays(days: number, rows: AnalyticsDay[]): Day[] {
  const byDay = new Map(rows.map((r) => [r.day, r]));
  const today = utcToday();
  return Array.from({ length: days }, (_, i) => {
    const ms = today - (days - 1 - i) * DAY_MS;
    return { ms, messages: byDay.get(dayKey(ms))?.roots ?? 0 };
  });
}

type Load =
  | { state: "loading" }
  | { state: "signed-out" }
  | { state: "failed" }
  | { state: "ready"; summary: AnalyticsSummary };

/**
 * Usage: how much of the plan is used and when it frees up, activity over
 * time, this month by model and by chat, and spending on the person's own keys.
 */
export function AnalyticsPage() {
  const userId = useApp((s) => s.user?.id ?? null);
  const [load, setLoad] = useState<Load>({ state: "loading" });

  const fetchSummary = useCallback(() => {
    // Plan usage lives with the account, so there is nothing to fetch until you sign in.
    if (!userId) {
      setLoad({ state: "signed-out" });
      return;
    }
    let alive = true;
    setLoad({ state: "loading" });
    fetchAnalyticsSummary()
      .then((summary) => alive && setLoad({ state: "ready", summary }))
      .catch((err) => {
        if (!alive) return;
        const signedOut = err instanceof CloudFetchError && (err.status === 401 || err.status === 403);
        setLoad({ state: signedOut ? "signed-out" : "failed" });
      });
    return () => {
      alive = false;
    };
  }, [userId]);

  // Runs again after signing in, when the user changes.
  useEffect(() => fetchSummary(), [fetchSummary]);

  return (
    <PageShell title="Usage" subtitle="How much of your plan you've used, what you use it for, and what your own keys cost.">
      <div data-e2e-usage>
      {load.state === "loading" ? (
        <div className="flex items-center justify-center rounded-2xl border border-line bg-paper py-12 text-[13px] text-ink-muted">
          <Loader2 className="mr-2 h-4 w-4 animate-spin" aria-hidden />
          Loading your plan…
        </div>
      ) : load.state === "signed-out" ? (
        <SignInCard />
      ) : load.state === "failed" ? (
        <Notice icon={<AlertTriangle />} text="Your plan usage didn't load. Check your internet connection." action={<Button onClick={() => fetchSummary()}>Try again</Button>} />
      ) : (
        <Overview summary={load.summary} />
      )}

      {/* The year of activity sits with the plan it comes from; a new account has nothing to show yet. */}
      {load.state === "ready" && load.summary.past_year?.some((r) => r.roots > 0) && (
        <section className="mt-3 rounded-2xl border border-line bg-paper p-4">
          <YearHeatmap rows={load.summary.past_year} />
        </section>
      )}

      <MonthUsage />
      </div>
    </PageShell>
  );
}

function Notice({ icon, text, action }: { icon: ReactNode; text: ReactNode; action: ReactNode }) {
  return (
    <section className="flex flex-wrap items-center gap-3 rounded-2xl border border-line bg-paper px-5 py-4 text-[13px] text-ink-muted">
      <span className="shrink-0 [&>svg]:h-4 [&>svg]:w-4" aria-hidden>
        {icon}
      </span>
      <span className="min-w-0 flex-1">{text}</span>
      {action}
    </section>
  );
}

function SignInCard() {
  const signingIn = useApp((s) => s.isLoadingAuth);
  const signInWithGoogle = useApp((s) => s.signInWithGoogle);
  const [failed, setFailed] = useState(false);
  const signIn = () => {
    setFailed(false);
    if (isWebAuthClient()) return startWebGoogleSignIn();
    signInWithGoogle().catch(() => setFailed(true));
  };
  return (
    <Notice
      icon={<LogIn />}
      text={
        failed ? (
          <span className="text-ink">That didn&rsquo;t work. Try again.</span>
        ) : (
          "Sign in to see how much of your plan you've used. Your plan usage is kept with your zWork account."
        )
      }
      action={
        <Button variant="primary" disabled={signingIn} onClick={signIn}>
          {signingIn ? "Signing in…" : "Sign in with Google"}
        </Button>
      }
    />
  );
}

function Overview({ summary }: { summary: AnalyticsSummary }) {
  const setView = useApp((s) => s.setView);
  const [range, setRange] = useState<"7" | "30">("7");
  const week = useMemo(() => lastDays(7, summary.past_week), [summary.past_week]);
  const month = useMemo(() => lastDays(30, summary.past_month), [summary.past_month]);
  const series = range === "7" ? week : month;
  const total = series.reduce((n, d) => n + d.messages, 0);
  const weekTotal = week.reduce((n, d) => n + d.messages, 0);
  // The 7 days before this week, from the 30-day series.
  const prevWeekTotal = month.slice(16, 23).reduce((n, d) => n + d.messages, 0);
  const tier = summary.user?.tier ?? "free";
  const isFree = tier === "free";
  const harder =
    isFree && summary.free_escalations_left != null
      ? { left: summary.free_escalations_left, limit: summary.free_escalations_limit ?? 3 }
      : null;

  const diff = weekTotal - prevWeekTotal;
  const trend =
    range === "30"
      ? `${plural(summary.root_requests_today, "message", "messages")} today.`
      : prevWeekTotal === 0 && weekTotal === 0
        ? "Nothing yet this week."
        : prevWeekTotal === 0
          ? "None the week before."
          : diff === 0
            ? "Same as the week before."
            : `${number.format(Math.abs(diff))} ${diff > 0 ? "more" : "fewer"} than the week before.`;

  const refills = summary.refills_at ? new Date(summary.refills_at) : null;
  const refillText =
    refills && !Number.isNaN(refills.getTime())
      ? `You've hit a limit. New tasks can start again ${refills.toLocaleString(undefined, { weekday: "long", hour: "numeric", minute: "2-digit" })}.`
      : "Limits free up bit by bit as older use drops off, so there's no single reset day. If one runs out, zWork waits until it frees up.";

  return (
    <div className="flex flex-col gap-3">
      <section aria-labelledby="usage-plan" className="rounded-2xl border border-line bg-paper p-4">
        <div className="flex items-start justify-between gap-3 px-1">
          <div className="min-w-0">
            <h2 id="usage-plan" className="text-[13px] font-semibold text-ink">
              {tier === "max" ? "Max plan" : tier === "pro" ? "Pro plan" : "Free plan"}
            </h2>
            <p className="mt-0.5 max-w-[60ch] text-[12.5px] leading-relaxed text-ink-muted">{refillText}</p>
          </div>
          <Button variant={isFree ? "primary" : "secondary"} onClick={() => setView("plan")}>
            {isFree ? "Upgrade" : "Manage plan"}
          </Button>
        </div>
        <div className="mt-3 grid grid-cols-[repeat(auto-fit,minmax(min(100%,200px),1fr))] gap-3">
          <Gauge label="This week" sub="Last 7 days" used={summary.weekly_used} limit={summary.weekly_limit} />
          <Gauge label="Right now" sub="Last 5 hours" used={summary.five_hour_used} limit={summary.five_hour_limit} />
        </div>
        {harder && (
          <p className="mt-3 px-1 text-[12.5px] text-ink-muted">
            Hard tasks: {plural(harder.left, "more goes", "more go")} to the stronger model in the next 30 days, out of {harder.limit}.
          </p>
        )}
      </section>

      <section aria-labelledby="usage-activity" className="rounded-2xl border border-line bg-paper p-4">
        <div className="flex flex-wrap items-start justify-between gap-x-6 gap-y-3 px-1">
          <div className="min-w-0">
            <h2 id="usage-activity" className="text-[13px] font-semibold text-ink">
              Messages
            </h2>
            <div className="mt-1 flex flex-wrap items-baseline gap-x-2">
              <span className="text-[34px] font-semibold leading-none tracking-[-0.03em] tabular-nums text-ink">{formatCount(total)}</span>
              <span className="text-[13px] text-ink-muted">in the last {range} days</span>
            </div>
            <p className="mt-2 text-[12.5px] text-ink-muted">
              {trend} {formatCount(summary.root_requests_total)} all time.
            </p>
          </div>
          <Segmented
            label="Time range"
            value={range}
            onChange={setRange}
            options={[
              { value: "7", label: "7 days" },
              { value: "30", label: "30 days" },
            ]}
          />
        </div>
        <div className="mt-4">
          {total === 0 ? (
            <p className="rounded-xl bg-paper-sunken px-4 py-10 text-center text-[13px] text-ink-muted">No messages in these {range} days.</p>
          ) : (
            <TrendChart
              key={range}
              kind="area"
              integer
              title={`Messages per day, last ${range} days`}
              seriesName="Messages"
              format={formatCount}
              data={series.map((d) => ({
                key: dayKey(d.ms),
                tick: dayLabel(d.ms, range === "7" ? { weekday: "short" } : { month: "short", day: "numeric" }),
                label: dayLabel(d.ms, { weekday: "short", month: "short", day: "numeric" }),
                value: d.messages,
              }))}
            />
          )}
        </div>
      </section>
    </div>
  );
}

/** A plan limit. The numbers are internal cost units, so only the share is shown. */
function Gauge({ label, sub, used, limit }: { label: string; sub: string; used: number; limit: number }) {
  const pct = limit > 0 ? Math.min(100, Math.round((used / limit) * 100)) : 0;
  const status: { tone: "warning" | "error"; text: string } | null =
    pct >= 100 ? { tone: "error", text: "Used up" } : pct >= 80 ? { tone: "warning", text: "Almost used up" } : null;
  return (
    <div
      className="flex items-center gap-4 rounded-xl bg-paper-sunken px-4 py-3"
      role="meter"
      aria-label={`${label}, ${sub.toLowerCase()}`}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={pct}
      aria-valuetext={`${pct}% used`}
    >
      <div className="relative shrink-0">
        <GaugeArc pct={pct} tone={status?.tone ?? "ink"} size={96} />
        <span className="absolute inset-x-0 top-[38%] text-center text-[19px] font-semibold tracking-tight tabular-nums text-ink">{pct}%</span>
      </div>
      <div className="min-w-0">
        <div className="text-[13px] font-medium text-ink">{label}</div>
        <div className="text-[12px] text-ink-muted">{sub}, used</div>
        {status && (
          <div className="mt-1.5">
            <StatusTag tone={status.tone}>{status.text}</StatusTag>
          </div>
        )}
      </div>
    </div>
  );
}

function Tip({ children, style }: { children: ReactNode; style: React.CSSProperties }) {
  return (
    <div
      role="tooltip"
      className="pointer-events-none absolute z-10 whitespace-nowrap rounded-lg border border-line bg-paper px-2.5 py-1.5 text-[12px] shadow-md"
      style={style}
    >
      {children}
    </div>
  );
}

/** One cell per day, a column per week (Sunday first), one hue from light to dark. */
const HEAT_LEVELS = ["bg-state-hover", "bg-ink/20", "bg-ink/35", "bg-ink/55", "bg-ink/80"];
const WEEKS = 53;

function YearHeatmap({ rows }: { rows: AnalyticsDay[] }) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const [tip, setTip] = useState<{ x: number; y: number; ms: number; value: number } | null>(null);

  const { cells, months, max } = useMemo(() => {
    const counts = new Map(rows.map((r) => [r.day, r.roots]));
    const today = utcToday();
    // Start on the Sunday 52 weeks before this week's Sunday.
    const start = today - (new Date(today).getUTCDay() + (WEEKS - 1) * 7) * DAY_MS;
    const cells = Array.from({ length: WEEKS * 7 }, (_, i) => {
      const ms = start + i * DAY_MS;
      return { ms, value: counts.get(dayKey(ms)) ?? 0, future: ms > today };
    });
    // A month name over the first week that starts in that month.
    const months: { col: number; label: string }[] = [];
    for (let w = 0; w < WEEKS; w++) {
      const d = new Date(start + w * 7 * DAY_MS);
      const prev = w === 0 ? null : new Date(start + (w - 1) * 7 * DAY_MS);
      if ((!prev || prev.getUTCMonth() !== d.getUTCMonth()) && !(w > WEEKS - 3 && months.length)) {
        months.push({ col: w, label: dayLabel(d.getTime(), { month: "short" }) });
      }
    }
    return { cells, months, max: Math.max(0, ...cells.map((c) => c.value)) };
  }, [rows]);

  const level = (v: number) => (v <= 0 || max === 0 ? 0 : Math.min(4, Math.ceil((v / max) * 4)));
  const grid = { gridTemplateColumns: `repeat(${WEEKS}, minmax(0, 1fr))` };
  const busiest = cells.reduce((b, c) => (c.value > b.value ? c : b), cells[0]);
  const total = cells.reduce((n, c) => n + c.value, 0);
  const activeDays = cells.filter((c) => c.value > 0).length;

  return (
    <>
    <div className="mb-4 flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
      <h2 className="text-[13px] font-semibold text-ink">Past year</h2>
      <p className="text-[12px] text-ink-muted">
        {max === 0
          ? "No messages in the last 12 months."
          : `${plural(total, "message", "messages")} on ${plural(activeDays, "day", "days")}. Busiest was ${dayLabel(
              busiest.ms,
              { month: "long", day: "numeric" },
            )}, with ${number.format(busiest.value)}.`}
      </p>
    </div>
    <div
      ref={wrapRef}
      className="relative"
      role="img"
      aria-label={
        max === 0
          ? "No messages in the past year."
          : `Messages per day over the past year. The busiest day was ${dayLabel(busiest.ms, {
              month: "long",
              day: "numeric",
            })} with ${plural(busiest.value, "message", "messages")}.`
      }
      onMouseLeave={() => setTip(null)}
    >
      <div className="grid gap-[3px] pb-1.5 text-[10.5px] text-ink-faint" style={grid}>
        {months.map((m) => (
          <span key={`${m.col}-${m.label}`} className="whitespace-nowrap" style={{ gridColumnStart: m.col + 1 }}>
            {m.label}
          </span>
        ))}
      </div>
      <div className="grid grid-flow-col grid-rows-7 gap-[3px]" style={grid}>
        {cells.map((c) => (
          <div
            key={c.ms}
            className={cn(
              "aspect-square rounded-[3px]",
              c.future ? "bg-transparent" : HEAT_LEVELS[level(c.value)],
              tip?.ms === c.ms && "ring-1 ring-ink",
            )}
            onMouseEnter={(e) => {
              if (c.future || !wrapRef.current) return setTip(null);
              const box = wrapRef.current.getBoundingClientRect();
              const cell = e.currentTarget.getBoundingClientRect();
              setTip({ x: cell.left + cell.width / 2 - box.left, y: cell.top - box.top, ms: c.ms, value: c.value });
            }}
          />
        ))}
      </div>
      <div className="mt-3 flex items-center justify-end gap-1.5 text-[11px] text-ink-faint">
        <span>Fewer</span>
        {HEAT_LEVELS.map((cls) => (
          <span key={cls} className={cn("h-2.5 w-2.5 rounded-[3px]", cls)} />
        ))}
        <span>More</span>
      </div>

      {tip && wrapRef.current && (
        <Tip
          style={{
            left: tip.x,
            top: tip.y - 6,
            transform:
              tip.x < 90
                ? "translate(-12px, -100%)"
                : tip.x > wrapRef.current.clientWidth - 90
                  ? "translate(calc(-100% + 12px), -100%)"
                  : "translate(-50%, -100%)",
          }}
        >
          <span className="font-medium text-ink">
            {dayLabel(tip.ms, { weekday: "short", month: "short", day: "numeric" })}
          </span>
          <span className="text-ink-muted"> · {plural(tip.value, "message", "messages")}</span>
        </Tip>
      )}
    </div>
    </>
  );
}
