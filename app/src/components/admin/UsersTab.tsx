import { useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { Badge, Button, SearchField, Segmented, useConfirm } from "../page/Page";
import {
  DataTable,
  ErrorBox,
  TabStatus,
  TabToolbar,
  TierBadge,
  UserCell,
  type ApiFetch,
  useAdminData,
} from "./shared";
import { formatDay, formatNumber, formatRelative, formatUsd } from "./format";
import { UserActivityPanel } from "./UserActivity";

export interface AdminUser {
  user_id: string;
  email: string;
  name: string;
  tier: string;
  created_at: string;
  last_activity: string | null;
  total_requests: number;
  total_prompt_tokens: number;
  total_completion_tokens: number;
  estimated_cost_usd: number;
  stripe_customer_id: string | null;
  subscription_status: string | null;
  runs_30d: number;
  scheduled_runs_30d: number;
  app_version: string | null;
  /** Free months of Pro: when they end (a past date means over) and why. `tier` doesn't count them. */
  free_pro_until: string | null;
  free_pro_note: string | null;
  /** When they got the team-only models, or null. */
  team_access_at: string | null;
}

export type FreeMonths = Pick<AdminUser, "free_pro_until" | "free_pro_note">;

export const hasFreeMonths = (u: FreeMonths) => !!u.free_pro_until && Date.parse(u.free_pro_until) > Date.now();

const TIERS = ["free", "pro", "max"] as const;

export function UsersTab({
  apiFetch,
  refreshKey,
  setTier,
  setFreeMonths,
  makeTeamCode,
  removeTeamAccess,
}: {
  apiFetch: ApiFetch;
  refreshKey: number;
  /** PUTs the new tier; throws on failure. */
  setTier: (userId: string, tier: string) => Promise<void>;
  /** Gives free months of Pro, or ends them when `months` is null; throws on failure. */
  setFreeMonths: (userId: string, months: number | null, note: string) => Promise<FreeMonths>;
  /** Makes a single-use code for the team-only models. */
  makeTeamCode: () => Promise<{ code: string; expires_at: string }>;
  /** Takes the team-only models away from a user; throws on failure. */
  removeTeamAccess: (userId: string) => Promise<void>;
}) {
  const { data, loading, error, reload, setData } = useAdminData<AdminUser[]>(apiFetch, "/api/admin/users", refreshKey);
  const [q, setQ] = useState("");
  const [tier, setTierFilter] = useState("all");
  const [saveError, setSaveError] = useState("");
  const [confirmDialog, confirm] = useConfirm();
  const [teamCode, setTeamCode] = useState<{ code: string; expires_at: string } | null>(null);
  const [codeBusy, setCodeBusy] = useState(false);

  const users = data ?? [];
  const counts = useMemo(() => {
    const c: Record<string, number> = {};
    for (const u of users) c[u.tier] = (c[u.tier] ?? 0) + 1;
    return c;
  }, [users]);

  const filtered = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return users.filter((u) => {
      if (tier !== "all" && u.tier !== tier) return false;
      if (!needle) return true;
      return (
        u.email.toLowerCase().includes(needle) ||
        u.name.toLowerCase().includes(needle) ||
        u.user_id.toLowerCase().includes(needle) ||
        (u.stripe_customer_id ?? "").toLowerCase().includes(needle)
      );
    });
  }, [users, q, tier]);

  async function changeTier(u: AdminUser, next: string) {
    if (next === u.tier) return;
    const ok = await confirm({
      title: `Move ${u.email} to ${next}?`,
      body:
        u.subscription_status && u.subscription_status !== "canceled"
          ? `They have a Stripe subscription (${u.subscription_status}). This only changes their tier in zWork, not their billing.`
          : "This changes their limits right away. It is recorded in the audit log.",
      confirmLabel: `Move to ${next}`,
      variant: "primary",
    });
    if (!ok) return;
    setSaveError("");
    const prev = u.tier;
    setData((rows) => rows && rows.map((r) => (r.user_id === u.user_id ? { ...r, tier: next } : r)));
    try {
      await setTier(u.user_id, next);
    } catch (e) {
      setData((rows) => rows && rows.map((r) => (r.user_id === u.user_id ? { ...r, tier: prev } : r)));
      setSaveError(`Couldn't change ${u.email}'s tier: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  async function newTeamCode() {
    setCodeBusy(true);
    setSaveError("");
    try {
      setTeamCode(await makeTeamCode());
    } catch (e) {
      setSaveError(`Couldn't make a team code: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setCodeBusy(false);
    }
  }

  async function takeTeamAccess(u: AdminUser) {
    const ok = await confirm({
      title: `Remove team access for ${u.email}?`,
      body: "They lose the team-only models right away. It is recorded in the audit log.",
      confirmLabel: "Remove access",
    });
    if (!ok) return;
    setSaveError("");
    try {
      await removeTeamAccess(u.user_id);
      setData((rows) => rows && rows.map((r) => (r.user_id === u.user_id ? { ...r, team_access_at: null } : r)));
    } catch (e) {
      setSaveError(`Couldn't remove ${u.email}'s team access: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  if (!data) return <TabStatus loading={loading} error={error} onRetry={reload} />;

  return (
    <div className="space-y-4">
      <TabToolbar
        right={
          <div className="flex items-center gap-2">
            <SearchField value={q} onChange={setQ} placeholder="Search name, email, user or Stripe id" />
            <Button className="shrink-0" onClick={() => void newTeamCode()} disabled={codeBusy}>
              {codeBusy ? "Making code…" : "Make team code"}
            </Button>
          </div>
        }
      >
        <Segmented
          label="Tier"
          value={tier}
          onChange={setTierFilter}
          options={[
            { value: "all", label: "All", count: users.length },
            ...TIERS.map((t) => ({ value: t, label: t[0].toUpperCase() + t.slice(1), count: counts[t] ?? 0 })),
          ]}
        />
      </TabToolbar>

      {saveError && <ErrorBox message={saveError} />}

      {teamCode && (
        <div role="status" className="flex flex-wrap items-center gap-3 rounded-2xl border border-line bg-paper-raised px-4 py-3 text-[12.5px] text-ink">
          <span className="min-w-0 flex-1">
            Team code: <code className="select-all rounded-md bg-paper-sunken px-1.5 py-0.5 font-mono text-ink">{teamCode.code}</code>
            <span className="ml-2 text-ink-muted">
              One person can use it, until {formatDay(teamCode.expires_at)}. It won't be shown again.
            </span>
          </span>
          <Button onClick={() => void navigator.clipboard?.writeText(teamCode.code)}>Copy</Button>
          <Button onClick={() => setTeamCode(null)}>Done</Button>
        </div>
      )}

      <DataTable
        rows={filtered}
        rowKey={(u) => u.user_id}
        defaultSort={{ key: "created_at", dir: "desc" }}
        empty={users.length === 0 ? "No users yet." : "No users match."}
        exportName="users"
        limit={100}
        expand={(u) => (
          <UserActivityPanel
            u={u}
            apiFetch={apiFetch}
            refreshKey={refreshKey}
            setFreeMonths={async (months, note) => {
              const next = await setFreeMonths(u.user_id, months, note);
              setData((rows) => rows && rows.map((r) => (r.user_id === u.user_id ? { ...r, ...next } : r)));
            }}
          />
        )}
        columns={[
          { key: "email", label: "User", render: (u) => <UserCell name={u.name} email={u.email} /> },
          {
            key: "tier",
            label: "Tier",
            render: (u) => (
              <span className="inline-flex items-center gap-1.5">
                <TierBadge tier={u.tier} />
                {hasFreeMonths(u) && u.tier === "free" && (
                  <span className="whitespace-nowrap text-[11px] text-ink-muted">Pro free until {formatDay(u.free_pro_until)}</span>
                )}
              </span>
            ),
          },
          {
            key: "team_access_at",
            label: "Team",
            value: (u) => (u.team_access_at ? Date.parse(u.team_access_at) : null),
            render: (u) =>
              u.team_access_at ? (
                <span className="inline-flex items-center gap-1.5">
                  <Badge tone="info">team</Badge>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      void takeTeamAccess(u);
                    }}
                    className="press ring-focus rounded-md px-1 text-[11.5px] text-ink-muted underline underline-offset-2 hover:text-ink"
                  >
                    Remove
                  </button>
                </span>
              ) : (
                <span className="text-ink-faint">—</span>
              ),
          },
          { key: "total_requests", label: "Requests", numeric: true, render: (u) => formatNumber(u.total_requests) },
          {
            key: "tokens",
            label: "Tokens",
            numeric: true,
            value: (u) => u.total_prompt_tokens + u.total_completion_tokens,
            render: (u) => formatNumber(u.total_prompt_tokens + u.total_completion_tokens),
          },
          { key: "runs_30d", label: "Runs 30d", numeric: true, render: (u) => formatNumber(u.runs_30d) },
          {
            key: "scheduled_runs_30d",
            label: "Scheduled",
            numeric: true,
            render: (u) =>
              u.scheduled_runs_30d ? (
                <span className="text-success">{formatNumber(u.scheduled_runs_30d)}</span>
              ) : (
                <span className="text-ink-faint">—</span>
              ),
          },
          { key: "estimated_cost_usd", label: "Est. cost", numeric: true, render: (u) => formatUsd(u.estimated_cost_usd) },
          {
            key: "app_version",
            label: "Version",
            mono: true,
            render: (u) => <span className="text-ink-muted">{u.app_version ?? "—"}</span>,
          },
          {
            key: "subscription_status",
            label: "Billing",
            render: (u) => <span className="text-ink-muted">{u.subscription_status ?? "—"}</span>,
          },
          {
            key: "last_activity",
            label: "Last active",
            numeric: true,
            value: (u) => (u.last_activity ? Date.parse(u.last_activity) : null),
            render: (u) => <span className="text-ink-muted">{formatRelative(u.last_activity)}</span>,
          },
          {
            key: "created_at",
            label: "Joined",
            numeric: true,
            value: (u) => Date.parse(u.created_at),
            render: (u) => <span className="text-ink-muted">{formatDay(u.created_at)}</span>,
          },
          {
            key: "set_tier",
            label: "Set tier",
            noSort: true,
            noExport: true,
            render: (u) => (
              <select
                value={u.tier}
                aria-label={`Tier for ${u.email}`}
                onClick={(e) => e.stopPropagation()}
                onChange={(e) => void changeTier(u, e.target.value)}
                className="ring-focus h-7 rounded-md border border-line bg-paper px-1.5 text-[12px] text-ink"
              >
                {TIERS.map((t) => (
                  <option key={t} value={t}>
                    {t}
                  </option>
                ))}
              </select>
            ),
          },
        ]}
      />
      {/* Portaled so the overlay covers the whole window, not just the page box. */}
      {confirmDialog && createPortal(confirmDialog, document.body)}
    </div>
  );
}
