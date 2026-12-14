import { useCallback, useEffect, useId, useState, type KeyboardEvent } from "react";
import { AlertTriangle, Loader2, MessageSquare } from "lucide-react";
import { cn } from "../lib/cn";
import { api, type UsageMonth } from "../lib/api";
import { useApp } from "../lib/store";
import { Badge, Button, IconTile, ListGroup, ListRow, SectionHeading, Switch, inputClass } from "./page/Page";

const usd = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
const usdWhole = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 0 });

/** `$12.40`, `$20`, or "under 1¢" for a sliver that would read as $0.00. */
function money(n: number): string {
  if (n > 0 && n < 0.005) return "under 1¢";
  return Number.isInteger(n) ? usdWhole.format(n) : usd.format(n);
}

function dayDate(key: string): Date {
  const [y, m, d] = key.split("-").map(Number);
  return new Date(y, m - 1, d);
}

/**
 * Settings → Usage, first block: what this month has cost on the user's own
 * keys, by day and by chat, and the monthly spending limit.
 */
export function SpendPanel() {
  const settings = useApp((s) => s.settings);
  const saveSettings = useApp((s) => s.saveSettings);
  const openChat = useApp((s) => s.openChat);
  const [data, setData] = useState<UsageMonth | null>(null);
  const [failed, setFailed] = useState(false);

  const load = useCallback(() => {
    setFailed(false);
    api.usageMonth().then(setData).catch(() => setFailed(true));
  }, []);
  useEffect(load, [load]);

  if (failed) {
    return (
      <section className="flex flex-wrap items-center gap-3 rounded-2xl border border-line bg-paper px-5 py-4 text-[13px] text-ink-muted">
        <AlertTriangle className="h-4 w-4 shrink-0" aria-hidden />
        <span className="min-w-0 flex-1">This month's spending didn't load.</span>
        <Button onClick={load}>Try again</Button>
      </section>
    );
  }
  if (!data) {
    return (
      <div className="flex items-center justify-center py-10 text-[13px] text-ink-muted">
        <Loader2 className="mr-2 h-4 w-4 animate-spin" aria-hidden />
        Adding up this month…
      </div>
    );
  }

  // Only models added with the user's own key (or Claude Code's sign-in) are billed to them.
  // The zWork plan's models are listed in Settings → Models too, under its own credential.
  const ownKeys = data.spent > 0 || (settings?.custom_models ?? []).some((m) => m.credential !== "zwork_router");
  const limit = settings?.monthly_limit_usd ?? data.limit;
  const share = limit > 0 ? data.spent / limit : 0;
  const status =
    limit <= 0 ? null : share >= 1 ? { tone: "error" as const, text: "Limit reached" } : share >= 0.8 ? { tone: "warning" as const, text: "Almost at your limit" } : null;
  const today = data.days[data.days.length - 1]?.spent ?? 0;
  const monthName = data.days.length ? dayDate(data.days[0].day).toLocaleDateString(undefined, { month: "long" }) : "";

  return (
    <div className="flex flex-col" data-e2e-spend>
      <section className="rounded-2xl border border-line bg-paper" aria-labelledby="spend-heading">
        <div className="flex flex-wrap items-end justify-between gap-x-8 gap-y-4 px-5 pb-4 pt-5">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <h3 id="spend-heading" className="text-[12.5px] font-normal text-ink-muted">
                Spent this month
              </h3>
              {status && <Badge tone={status.tone}>{status.text}</Badge>}
            </div>
            <div className="mt-1 flex flex-wrap items-baseline gap-x-2">
              <span data-testid="spend-total" className="text-[40px] font-semibold leading-none tracking-[-0.03em] tabular-nums text-ink">
                {money(data.spent)}
              </span>
              {limit > 0 && <span className="text-[13px] text-ink-muted">of your {money(limit)} limit</span>}
            </div>
            <p className="mt-2 max-w-[52ch] text-[12.5px] leading-relaxed text-ink-muted">
              {ownKeys
                ? "What replies on your own keys cost in " + monthName + ", at each provider's list price. Your provider's bill has the final figure."
                : "Nothing here is billed to you: your models run on a plan you already pay for. If you add a model with your own key, what it costs shows up here."}
            </p>
          </div>
          <dl className="flex gap-8">
            <Figure label="Today" value={money(today)} />
            {data.plan_covered > 0 && <Figure label="Covered by your plan" value={money(data.plan_covered)} />}
          </dl>
        </div>
        <div className="border-t border-line px-5 pb-4 pt-3">
          <h3 className="mb-3 text-[13px] font-semibold text-ink">By day</h3>
          <SpendChart days={data.days} />
          {data.unpriced > 0 && (
            <p className="mt-3 text-[12px] text-ink-muted">
              {data.unpriced === 1 ? "1 reply" : `${data.unpriced} replies`} used a model with no published price, so{" "}
              {data.unpriced === 1 ? "it isn't" : "they aren't"} in these totals.
            </p>
          )}
        </div>
      </section>

      {data.top_chats.length > 0 && (
        <>
          <SectionHeading title="Chats that cost the most" description="This month, on your own keys. Deleted chats aren't counted." />
          <ListGroup>
            {data.top_chats.map((c) => (
              <ListRow
                key={c.id}
                icon={
                  <IconTile>
                    <MessageSquare />
                  </IconTile>
                }
                title={c.title || "Untitled chat"}
                trailing={<span className="text-[13px] tabular-nums text-ink">{money(c.spent)}</span>}
                onClick={() => void openChat(c.id)}
              />
            ))}
          </ListGroup>
        </>
      )}

      <LimitControl
        limit={limit}
        ownKeys={ownKeys}
        onSave={async (v) => {
          await saveSettings({ monthly_limit_usd: v });
          load();
        }}
      />
    </div>
  );
}

function Figure({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt className="text-[12px] text-ink-muted">{label}</dt>
      <dd className="mt-0.5 text-[20px] font-semibold tracking-tight tabular-nums text-ink">{value}</dd>
    </div>
  );
}

/** The monthly limit: off by default; on, it asks for an amount in dollars. */
function LimitControl({ limit, ownKeys, onSave }: { limit: number; ownKeys: boolean; onSave: (v: number) => Promise<void> }) {
  const inputId = useId();
  const on = limit > 0;
  const [draft, setDraft] = useState(on ? String(limit) : "");
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => setDraft(limit > 0 ? String(limit) : ""), [limit]);
  const open = on || editing;

  const save = async (value: number) => {
    setSaving(true);
    setError(null);
    try {
      await onSave(value);
      setEditing(false);
    } catch {
      setError("That didn't save. Try again.");
    } finally {
      setSaving(false);
    }
  };

  const submit = () => {
    const v = Number(draft.replace(/[$,\s]/g, ""));
    if (!Number.isFinite(v) || v <= 0) {
      setError("Enter an amount in dollars, like 20.");
      return;
    }
    if (v === limit) return;
    void save(Math.round(v * 100) / 100);
  };

  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") submit();
  };

  return (
    <>
      <SectionHeading
        title="Monthly limit"
        description={
          ownKeys
            ? "When this month's spending on your own keys reaches the limit, zWork stops starting new work on those models until next month or until you raise it. You'll see a heads-up at 80%."
            : "Applies to models you add with your own key. Your plan has its own limits."
        }
      />
      <div className="rounded-2xl border border-line bg-paper px-4 py-3">
        <div className="flex items-center justify-between gap-3">
          <div className="min-w-0">
            <div className="text-[13px] font-semibold text-ink">Stop at a monthly limit</div>
            <div className="text-[12px] text-ink-muted">{on ? `On, at ${money(limit)} a month` : "Off"}</div>
          </div>
          <Switch
            label="Stop at a monthly limit"
            checked={open}
            disabled={saving}
            onChange={() => {
              if (on) void save(0);
              else {
                setEditing((x) => !x);
                setError(null);
              }
            }}
          />
        </div>
        {open && (
          <div className="mt-3 flex flex-wrap items-end gap-2 border-t border-line pt-3">
            <div className="w-40">
              <label htmlFor={inputId} className="mb-1.5 block text-[12.5px] font-medium text-ink">
                Limit per month
              </label>
              <div className="relative">
                <span className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-[13px] text-ink-muted" aria-hidden>
                  $
                </span>
                <input
                  id={inputId}
                  inputMode="decimal"
                  autoFocus={editing && !on}
                  value={draft}
                  onChange={(e) => setDraft(e.target.value)}
                  onKeyDown={onKey}
                  placeholder="20"
                  aria-invalid={error ? true : undefined}
                  aria-describedby={error ? `${inputId}-error` : undefined}
                  className={cn(inputClass, "pl-6 tabular-nums")}
                />
              </div>
            </div>
            <Button variant="primary" disabled={saving || draft.trim() === "" || Number(draft) === limit} onClick={submit}>
              {on ? "Update" : "Set limit"}
            </Button>
          </div>
        )}
        {error && (
          <p id={`${inputId}-error`} role="alert" className="mt-2 text-[12px] text-error">
            {error}
          </p>
        )}
      </div>
    </>
  );
}

const CHART_H = 120;

/** Spend per day, day 1 to today. One series, so no legend; a tooltip and a table for screen readers. */
function SpendChart({ days }: { days: UsageMonth["days"] }) {
  const [active, setActive] = useState<number | null>(null);
  const max = Math.max(0, ...days.map((d) => d.spent));

  if (max === 0) {
    return <p className="py-6 text-center text-[13px] text-ink-muted">Nothing billed to your own keys yet this month.</p>;
  }

  const top = niceTop(Math.max(max, 0.01));
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    const from = active ?? days.length;
    setActive(Math.min(days.length - 1, Math.max(0, from + (e.key === "ArrowLeft" ? -1 : 1))));
  };
  const tip = active !== null ? days[active] : null;
  const label = (key: string, opts: Intl.DateTimeFormatOptions) => dayDate(key).toLocaleDateString(undefined, opts);

  return (
    <div>
      <div className="flex">
        <div className="relative w-12 shrink-0 text-[11px] tabular-nums text-ink-muted" style={{ height: CHART_H }} aria-hidden>
          {[top, 0].map((t) => (
            <span key={t} className="absolute right-2 -translate-y-1/2" style={{ top: `${(1 - t / top) * 100}%` }}>
              {money(t)}
            </span>
          ))}
        </div>
        <div
          className="ring-focus relative min-w-0 flex-1 rounded-sm"
          style={{ height: CHART_H }}
          tabIndex={0}
          role="group"
          aria-label="Spending per day. Use the left and right arrow keys to read each day."
          onKeyDown={onKey}
          onBlur={() => setActive(null)}
          onMouseLeave={() => setActive(null)}
        >
          {[top, top / 2, 0].map((t) => (
            <div
              key={t}
              className={cn("absolute inset-x-0 border-t", t === 0 ? "border-line-strong" : "border-dashed border-line/70")}
              style={{ top: `${(1 - t / top) * 100}%` }}
            />
          ))}
          <div className="absolute inset-0 flex">
            {days.map((d, i) => (
              <div key={d.day} className="flex flex-1 items-end justify-center px-px" onMouseEnter={() => setActive(i)}>
                <div
                  className={cn("w-[70%] max-w-[18px] rounded-t-[4px] transition-colors", active === i ? "bg-ink" : "bg-ink-muted")}
                  style={{ height: d.spent > 0 ? Math.max(2, (d.spent / top) * CHART_H) : 0 }}
                />
              </div>
            ))}
          </div>
          {tip && active !== null && (
            <div
              role="tooltip"
              className="pointer-events-none absolute z-10 whitespace-nowrap rounded-lg border border-line bg-paper px-2.5 py-1.5 text-[12px] shadow-md"
              style={{
                left: `${((active + 0.5) / days.length) * 100}%`,
                bottom: Math.min(CHART_H - 40, Math.max(2, (tip.spent / top) * CHART_H) + 8),
                transform:
                  active < days.length * 0.25 ? "translateX(-12px)" : active > days.length * 0.75 ? "translateX(calc(-100% + 12px))" : "translateX(-50%)",
              }}
            >
              <div className="font-medium text-ink">{label(tip.day, { weekday: "short", month: "short", day: "numeric" })}</div>
              <div className="tabular-nums text-ink-muted">{tip.spent > 0 ? money(tip.spent) : "Nothing"}</div>
            </div>
          )}
        </div>
      </div>
      <div className="ml-12 mt-2 flex h-4 text-[11px] text-ink-muted" aria-hidden>
        {days.map((d, i) => (
          <span key={d.day} className="relative min-w-0 flex-1">
            {(i === 0 || i === days.length - 1 || ((i + 1) % 7 === 0 && i < days.length - 3)) && (
              <span className={cn("absolute whitespace-nowrap", i === 0 ? "left-0" : i === days.length - 1 ? "right-0" : "left-1/2 -translate-x-1/2")}>
                {label(d.day, { month: "short", day: "numeric" })}
              </span>
            )}
          </span>
        ))}
      </div>
      <table className="sr-only">
        <caption>Spending per day this month</caption>
        <thead>
          <tr>
            <th scope="col">Day</th>
            <th scope="col">Spent</th>
          </tr>
        </thead>
        <tbody>
          {days.map((d) => (
            <tr key={d.day}>
              <td>{label(d.day, { weekday: "long", month: "long", day: "numeric" })}</td>
              <td>{money(d.spent)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** A clean top for the axis: 1, 2 or 5 × 10ⁿ, at or above the highest day. */
function niceTop(max: number): number {
  const pow = 10 ** Math.floor(Math.log10(max));
  return ([1, 2, 5, 10].map((m) => m * pow).find((s) => s >= max) ?? max);
}
