import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, ChevronLeft, AlertCircle, Plus, Lock } from "lucide-react";
import { cn } from "../lib/cn";
import { MENU_PANEL, MENU_TRIGGER, menuPlacement, type MenuPlacement } from "../lib/menu";
import { GlideGroup } from "./Glide";
import { IS_WEB } from "../lib/api";
import { acceptTeamNotice, fetchAnalyticsSummary, getCloudToken } from "../lib/cloud";
import { useApp, EFFORTS } from "../lib/store";
import { useConfirm } from "./page/Page";

/**
 * Hosted tiers: how much of the allowance a message uses next to zWork's
 * everyday model (from typical-task cost at floor prices), and the plan that
 * unlocks it. zWork routes each task itself, so its cost varies; free users
 * get a few tasks a month on the stronger model.
 */
const HOSTED_TIERS: Record<string, { multiplier: string; plan: 0 | 1 | 2 }> = {
  "zwork-auto": { multiplier: "", plan: 0 },
  "zwork-free": { multiplier: "", plan: 0 },
  "zwork-apex": { multiplier: "30×", plan: 1 },
};
const PLAN_RANK = { free: 0, pro: 1, max: 2 } as const;
/** Team-only models: listed by the cloud for zWork team accounts only. */
const isTeam = (id: string) => id.startsWith("zwork-team-");
const PLAN_NAME = ["Free", "Pro", "Max"] as const;
/** zWork free's training warning is read once per install. */
const FREE_NOTICE_KEY = "zwork:free-notice-accepted";
/** Storage can throw (private mode, blocked storage); then the notice shows again. */
function freeNoticeSeen() {
  try { return !!localStorage.getItem(FREE_NOTICE_KEY); } catch { return false; }
}

export function ModelPicker() {
  const model = useApp((s) => s.model);
  const setModel = useApp((s) => s.setModel);
  const providers = useApp((s) => s.providers);
  const setView = useApp((s) => s.setView);
  const openAddModel = useApp((s) => s.openAddModel);
  const effort = useApp((s) => s.effort);
  const setEffort = useApp((s) => s.setEffort);
  const plan = PLAN_RANK[useApp((s) => s.user?.tier) ?? "free"];
  const teamAccepted = useApp((s) => !!s.user?.team_accepted);
  const [confirmDialog, confirm] = useConfirm();

  /** The first time someone picks a team model, they read and accept what it means. */
  const pickTeam = async (id: string) => {
    const ok = await confirm({
      title: "Before you use team models",
      body:
        "These models are for the zWork team to test. They run on NVIDIA's free trial service, " +
        "and NVIDIA may use what you send them to train its models, so don't send anything private. " +
        "We'll only ask once.",
      confirmLabel: "I understand",
      variant: "primary",
    });
    if (!ok) return;
    try {
      await acceptTeamNotice();
    } catch (e) {
      await confirm({
        title: "Couldn't save that",
        body: `${e instanceof Error ? e.message : String(e)} Try again in a moment.`,
        confirmLabel: "OK",
        variant: "primary",
      });
      return;
    }
    useApp.setState((s) => ({ user: s.user && { ...s.user, team_accepted: true } }));
    setModel(id);
  };

  /** The first time someone picks zWork free, they read that it may train on what they send. */
  const pickFree = async (id: string) => {
    const ok = await confirm({
      title: "Before you use zWork free",
      body:
        "zWork free runs on free models from other AI companies. It doesn't use your allowance, " +
        "but those companies may train their models on what you send, so don't send anything private. " +
        "It has a daily limit and can't look at images. We'll only ask once.",
      confirmLabel: "I understand",
      variant: "primary",
    });
    if (!ok) return;
    try { localStorage.setItem(FREE_NOTICE_KEY, "1"); } catch { /* private mode: ask again next time */ }
    setModel(id);
  };

  const [open, setOpen] = useState(false);
  // The side menu with the user's own models.
  const [moreOpen, setMoreOpen] = useState(false);
  // Where the side menu sits: level with the "Your models" row, growing away from the screen edge.
  const [side, setSide] = useState<{ top?: number; bottom?: number; maxHeight: number }>({ maxHeight: 480 });
  const openMore = (row: HTMLElement) => {
    const root = ref.current?.getBoundingClientRect();
    const r = row.getBoundingClientRect();
    if (root) {
      setSide(
        place.dropDown
          ? { top: r.top - root.top - 5, maxHeight: Math.min(480, window.innerHeight - r.top - 8) }
          : { bottom: root.bottom - r.bottom - 5, maxHeight: Math.min(480, r.bottom - 8) },
      );
    }
    setMoreOpen(true);
  };
  const [place, setPlace] = useState<MenuPlacement>({ dropDown: false, maxHeight: 480 });
  const [freeEscalationsLeft, setFreeEscalationsLeft] = useState<number | null>(null);
  const ref = useRef<HTMLDivElement>(null);


  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);

  // Free users see how many harder tasks the router may still escalate.
  useEffect(() => {
    if (!open || plan > 0 || IS_WEB || !getCloudToken()) return;
    let live = true;
    fetchAnalyticsSummary()
      .then((s) => { if (live) setFreeEscalationsLeft(s.free_escalations_left ?? null); })
      .catch(() => {});
    return () => { live = false; };
  }, [open, plan]);

  const models = providers?.models ?? [];
  const current = models.find((m) => m.id === model);
  const thinksOnOnly = current?.credential === "zai" || /api\.z\.ai|open\.bigmodel\.cn/.test(current?.base_url_override ?? "");
  const displayName = current?.name ?? (models.length === 0 ? "No models" : "Choose model");
  const effortLabel = EFFORTS.find((e) => e.id === effort)?.label ?? "Medium";
  // zWork's own models stay in the menu; the user's own models open to the side
  // so a long list doesn't push Effort off screen. The one in use stays visible.
  const own = models.filter((m) => !HOSTED_TIERS[m.id] && !isTeam(m.id));
  const main = models.filter((m) => HOSTED_TIERS[m.id] || isTeam(m.id) || m.id === model);

  const row = (m: (typeof models)[number]) => {
    const selected = m.id === model;
    const hosted = HOSTED_TIERS[m.id];
    const locked = !!hosted && plan < hosted.plan;
    const disabled = !m.configured || locked;
    let note = "";
    if (locked) note = `${PLAN_NAME[hosted.plan]} plan`;
    else if (m.id === "zwork-auto" && plan === 0 && freeEscalationsLeft !== null) {
      note = `${freeEscalationsLeft} harder task${freeEscalationsLeft === 1 ? "" : "s"} left this month`;
    }
    return (
      <button
        key={m.id}
        role="option"
        data-glide=""
        data-active={selected || undefined}
        aria-selected={selected}
        aria-disabled={disabled}
        onClick={() => {
          if (locked) { setOpen(false); setView("plan"); return; }
          if (disabled) return;
          setOpen(false);
          if (isTeam(m.id) && !teamAccepted) { void pickTeam(m.id); return; }
          if (m.id === "zwork-free" && !freeNoticeSeen()) { void pickFree(m.id); return; }
          setModel(m.id);
        }}
        className={cn(
          "press group flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left focus-visible:outline-none",
          // Keeps its fill on hover; the glide highlight steps aside (data-active) rather than
          // stack on it. Text sits at 4.6:1 here in the tightest themes: a stronger hover fill
          // would break AA in five of them.
          selected && "bg-ink/5",
          disabled && !locked && "cursor-not-allowed opacity-50",
        )}
      >
        <span className={cn("flex-1 min-w-0", locked && "opacity-55")}>
          <span className="flex items-center gap-1.5">
            <span className="truncate text-[12.5px] font-medium text-ink">{m.name}</span>
            {hosted?.multiplier && (
              <span className="shrink-0 rounded-full bg-paper-sunken px-1.5 py-px text-[10px] font-medium tabular-nums text-ink-soft">
                {hosted.multiplier}
              </span>
            )}
          </span>
          {/* zWork free's tag is the point of the row, so it wraps rather than cuts off.
              Every tag uses ink-soft so it stays above 4.5:1 on the raised menu and the hover fill. */}
          <span className={cn("block text-[11px] text-ink-soft", m.id === "zwork-free" ? "leading-4" : "truncate")}>
            {m.subtitle}
            {note && ` · ${note}`}
            {!m.configured && !m.subtitle?.includes("sign in") && " · needs a key"}
          </span>
        </span>
        {locked ? (
          <Lock className="h-3.5 w-3.5 shrink-0 text-ink-faint" />
        ) : !m.configured ? (
          <AlertCircle className="h-3.5 w-3.5 shrink-0 text-ink-faint" />
        ) : selected ? (
          <Check className="h-3.5 w-3.5 shrink-0 text-ink" />
        ) : null}
      </button>
    );
  };

  return (
    <div ref={ref} className="relative flex min-w-0">
      <button
        type="button"
        onClick={() => { setPlace(menuPlacement(ref.current)); setMoreOpen(false); setOpen((v) => !v); }}
        title={displayName}
        className={cn(MENU_TRIGGER, "min-w-0 shrink", open && "bg-ink/5 text-ink")}
      >
        <span className="max-w-[200px] truncate text-ink">{displayName}</span>
        <span className="hidden text-ink-faint [@container(min-width:440px)]:inline">{effortLabel}</span>
        <ChevronDown className={cn("h-3.5 w-3.5 shrink-0 text-ink-muted transition-transform", open && "rotate-180")} />
      </button>

      {open && (
        <GlideGroup
          role="listbox"
          onPointerOver={(e) => {
            const t = e.target as Element;
            if (t.closest("[data-glide]") && !t.closest("[aria-haspopup]")) setMoreOpen(false);
          }}
          style={{ maxHeight: Math.min(480, place.maxHeight) }}
          className={cn(
            MENU_PANEL,
            "right-0 w-[320px]",
            place.dropDown ? "top-[calc(100%+8px)] origin-top-right" : "bottom-[calc(100%+8px)] origin-bottom-right",
          )}
        >

          {models.length === 0 && (
            <div className="px-3 py-4 text-center text-[12px] text-ink-soft">
              No models configured.{" "}
              <button
                type="button"
                className="text-ink underline underline-offset-2"
                onClick={() => { setOpen(false); openAddModel(); }}
              >
                Add one in Settings
              </button>
            </div>
          )}

          {main.map(row)}

          {own.length > 0 && (
            <button
              type="button"
              data-glide=""
              data-active={moreOpen || undefined}
              aria-haspopup="listbox"
              aria-expanded={moreOpen}
              onPointerEnter={(e) => openMore(e.currentTarget)}
              onClick={(e) => (moreOpen ? setMoreOpen(false) : openMore(e.currentTarget))}
              className={cn(
                "press flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[12.5px] text-ink focus-visible:outline-none",
                // Same as a selected row: keeps its fill on hover; a stronger one would break AA.
                moreOpen && "bg-ink/5",
              )}
            >
              <ChevronLeft className="h-3.5 w-3.5 text-ink-muted" />
              <span className="flex-1">Your models</span>
              <span className="text-[11px] tabular-nums text-ink-soft">{own.length}</span>
            </button>
          )}

          {/* z.ai's own API only switches thinking on or off, so every level would do the same. */}
          {!thinksOnOnly && <div className="mt-1 border-t border-line px-2.5 pt-2.5 pb-2">
            <div className="pb-1.5 text-[12px] font-medium text-ink-soft">Effort</div>
            <div role="radiogroup" aria-label="Effort" className="grid grid-cols-5 gap-0.5 rounded-lg bg-paper-sunken p-0.5">
              {EFFORTS.map((e) => (
                <button
                  key={e.id}
                  type="button"
                  role="radio"
                  aria-checked={effort === e.id}
                  onClick={() => setEffort(e.id)}
                  className={cn(
                    "press rounded-md py-1 text-[11.5px] font-medium transition-colors",
                    effort === e.id ? "bg-paper text-ink shadow-sm" : "text-ink-soft hover:text-ink",
                  )}
                >
                  {e.label}
                </button>
              ))}
            </div>
            <div className="pt-1.5 text-[10.5px] leading-4 text-ink-soft">
              Higher effort thinks longer and uses more of your allowance.
            </div>
          </div>}

          <div className="border-t border-line pt-1">
            {IS_WEB ? (
              <div className="px-2.5 py-2 text-[11.5px] text-ink-soft">
                Apex and custom models are in the desktop app.
              </div>
            ) : (
              <button
                type="button"
                data-glide=""
                onClick={() => { setOpen(false); openAddModel(); }}
                className="press flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[12px] text-ink-soft hover:text-ink focus-visible:outline-none"
              >
                <Plus className="h-3.5 w-3.5" />
                Add custom model
              </button>
            )}
          </div>
        </GlideGroup>
      )}

      {open && moreOpen && own.length > 0 && (
        <GlideGroup
          role="listbox"
          aria-label="Your models"
          style={side}
          className={cn(MENU_PANEL, "right-[326px] w-[280px]", place.dropDown ? "origin-top-right" : "origin-bottom-right")}
        >
          {own.map(row)}
        </GlideGroup>
      )}
      {/* The composer sits in a transformed box, which would trap a fixed overlay inside it. */}
      {confirmDialog && createPortal(confirmDialog, document.body)}
    </div>
  );
}
