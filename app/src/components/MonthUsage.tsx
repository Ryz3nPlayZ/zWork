import { useCallback, useEffect, useId, useState, type KeyboardEvent, type ReactNode } from "react";
import { AlertTriangle, CalendarClock, Loader2, MessageSquare } from "lucide-react";
import { cn } from "../lib/cn";
import { api, type UsageMonth } from "../lib/api";
import { useApp } from "../lib/store";
import { Button, SectionHeading, Switch, inputClass } from "./page/Page";
import { BarList } from "./charts/BarList";
import { TrendChart } from "./charts/TrendChart";

const usd = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
const usdWhole = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 0 });
const count = new Intl.NumberFormat();

/** `$12.40`, `$20`, or "under 1¢" for a sliver that would read as $0.00. */
function money(n: number): string {
  if (n > 0 && n < 0.005) return "under 1¢";
  return Number.isInteger(n) ? usdWhole.format(n) : usd.format(n);
}

function replies(n: number): string {
  return `${count.format(n)} ${n === 1 ? "reply" : "replies"}`;
}

function dayDate(key: string): Date {
  const [y, m, d] = key.split("-").map(Number);
  return new Date(y, m - 1, d);
}

/**
 * The model as people know it. New replies store the provider's model id
 * ("anthropic/claude-sonnet-4.5"); older ones store zWork's id for the model.
 */
export function modelName(id: string, custom: { id: string; name: string; model_id: string }[]): string {
  if (!id) return "Unknown model";
  if (id === "__claude_code__") return "Claude Code";
  const mine = custom.find((m) => m.id === id || m.model_id === id);
  if (mine?.name) return mine.name;
  return id.split("/").pop() || id;
}

/**
 * The Usage page's local half, kept on this computer: this month's replies by
 * model and by chat, what they cost on the person's own keys, and the limit.
 */
export function MonthUsage() {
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
      <section className="mt-8 flex flex-wrap items-center gap-3 rounded-2xl border border-line bg-paper px-5 py-4 text-[13px] text-ink-muted">
        <AlertTriangle className="h-4 w-4 shrink-0" aria-hidden />
        <span className="min-w-0 flex-1">This month's replies and spending didn't load.</span>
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

  const custom = settings?.custom_models ?? [];
  // Only models added with the user's own key (or Claude Code's sign-in) are billed to them.
  const ownKeys = data.spent > 0 || custom.some((m) => m.credential !== "zwork_router");
  const limit = settings?.monthly_limit_usd ?? data.limit;
  const share = limit > 0 ? data.spent / limit : 0;
  const status =
    limit <= 0 ? null : share >= 1 ? { tone: "error" as const, text: "Limit reached" } : share >= 0.8 ? { tone: "warning" as const, text: "Almost at your limit" } : null;
  const today = data.days[data.days.length - 1]?.spent ?? 0;
  const first = data.days.length ? dayDate(data.days[0].day) : new Date();
  const monthName = first.toLocaleDateString(undefined, { month: "long" });
  const resets = new Date(first.getFullYear(), first.getMonth() + 1, 1).toLocaleDateString(undefined, { month: "long", day: "numeric" });
  const total = data.by_model.reduce((n, m) => n + m.replies, 0);
  const spentDays = data.days.some((d) => d.spent > 0);

  return (
    <div className="flex flex-col" data-e2e-spend>
      <SectionHeading
        title={`${monthName} so far`}
        description={total > 0 ? `${replies(total)} since ${monthName} 1, across every model you use.` : undefined}
      />
      {total === 0 ? (
        <p className="rounded-2xl border border-line bg-paper px-5 py-6 text-center text-[13px] text-ink-muted">
          No replies yet this month. Once you start a chat, you'll see which models and chats you use most.
        </p>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,260px),1fr))] gap-3">
          <section aria-labelledby="usage-by-model" className="min-w-0 rounded-2xl border border-line bg-paper p-2">
            <h3 id="usage-by-model" className="px-2 pb-1 pt-2 text-[13px] font-semibold text-ink">
              By model
            </h3>
            <BarList
              label="Replies by model"
              items={data.by_model.map((m) => ({
                key: m.model,
                label: modelName(m.model, custom),
                value: m.replies,
                valueText: replies(m.replies),
                meta: m.spent > 0 ? `${money(m.spent)} on your key` : undefined,
              }))}
            />
          </section>
          <section aria-labelledby="usage-by-chat" className="min-w-0 rounded-2xl border border-line bg-paper p-2">
            <h3 id="usage-by-chat" className="px-2 pb-1 pt-2 text-[13px] font-semibold text-ink">
              Busiest chats and tasks
            </h3>
            <BarList
              label="Replies by chat and scheduled task"
              items={data.top_chats.map((c) => {
                const task = c.kind === "automation";
                return {
                  key: c.id,
                  label: c.title || (task ? "Untitled task" : "Untitled chat"),
                  icon: task ? <CalendarClock aria-label="Scheduled task" /> : <MessageSquare aria-label="Chat" />,
                  value: c.replies,
                  valueText: replies(c.replies),
                  meta: c.spent > 0 ? `${money(c.spent)} on your key` : undefined,
                  onClick: () => void openChat(c.id),
                };
              })}
            />
          </section>
        </div>
      )}

      <SectionHeading
        title="Spending on your own keys"
        description={
          ownKeys
            ? `What replies on your own keys cost in ${monthName}, at each provider's list price. Your provider's bill has the final figure.`
            : "Nothing here is billed to you: your models run on a plan you already pay for. If you add a model with your own key, what it costs shows up here."
        }
      />
      <section aria-label="Spending on your own keys" className="rounded-2xl border border-line bg-paper p-4">
        <div className="flex flex-wrap items-end justify-between gap-x-8 gap-y-3 px-1">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
              <span data-testid="spend-total" className="text-[34px] font-semibold leading-none tracking-[-0.03em] tabular-nums text-ink">
                {money(data.spent)}
              </span>
              <span className="text-[13px] text-ink-muted">{limit > 0 ? `of your ${money(limit)} limit` : "this month"}</span>
              {status && <StatusTag tone={status.tone}>{status.text}</StatusTag>}
            </div>
            <p className="mt-2 text-[12.5px] text-ink-muted">Starts again from $0 on {resets}.</p>
          </div>
          <dl className="flex gap-8">
            <Figure label="Today" value={money(today)} />
            {data.plan_covered > 0 && <Figure label="Covered by your plan" value={money(data.plan_covered)} />}
          </dl>
        </div>
        {limit > 0 && (
          <div
            role="progressbar"
            aria-label="Share of your monthly limit"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.min(100, Math.round(share * 100))}
            className="mx-1 mt-4 h-1.5 overflow-hidden rounded-full bg-ink/[0.07]"
          >
            <div
              className={cn(
                "h-full rounded-full transition-transform duration-300 ease-smooth motion-reduce:transition-none",
                status?.tone === "error" ? "bg-error" : status?.tone === "warning" ? "bg-warning" : "bg-ink",
              )}
              style={{ transform: `translateX(-${100 - Math.min(100, share > 0 ? Math.max(3, share * 100) : 0)}%)` }}
            />
          </div>
        )}
        <div className="mt-4">
          {spentDays ? (
            <TrendChart
              kind="bar"
              title="Spending per day this month"
              seriesName="Spent"
              height={150}
              format={money}
              data={data.days.map((d) => {
                const date = dayDate(d.day);
                return {
                  key: d.day,
                  tick: date.toLocaleDateString(undefined, { month: "short", day: "numeric" }),
                  label: date.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" }),
                  value: d.spent,
                };
              })}
            />
          ) : (
            <p className="rounded-xl bg-paper-sunken px-4 py-6 text-center text-[13px] text-ink-muted">Nothing billed to your own keys yet this month.</p>
          )}
        </div>
        {data.unpriced > 0 && (
          <p className="mt-3 px-1 text-[12px] text-ink-muted">
            {data.unpriced === 1 ? "1 reply" : `${count.format(data.unpriced)} replies`} used a model with no published price, so{" "}
            {data.unpriced === 1 ? "it isn't" : "they aren't"} in these totals.
          </p>
        )}
      </section>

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
      <dd className="mt-0.5 text-[18px] font-semibold tracking-tight tabular-nums text-ink">{value}</dd>
    </div>
  );
}

/**
 * A short status in ink beside a coloured dot. The house Badge tints its text
 * with the status colour, which is too faint to read in amber on a light page.
 */
export function StatusTag({ tone, children }: { tone: "warning" | "error"; children: ReactNode }) {
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border border-line px-2 py-px text-[11px] font-medium leading-4 text-ink">
      <span aria-hidden className={tone === "error" ? "h-1.5 w-1.5 rounded-full bg-error" : "h-1.5 w-1.5 rounded-full bg-warning"} />
      {children}
    </span>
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
